import {
    STATS_KV_KEY,
    VERSION_PATTERN,
    computeDashboardAnalytics,
    getGitHubReleasesCached,
    getLegacyCompatibleStatsFromD1,
    importStoreAcquisitions,
    migrateKvBaselineToD1,
    recordPingEventD1,
    validatePingPayload,
} from "./analytics.mjs";
import {
    authorizeAdmin,
    buildSessionCookie,
    clearSessionCookie,
    constantTimeEqual,
    createSessionToken,
} from "./auth.mjs";
import {
    DASHBOARD_CSP,
    renderDashboardHtml,
    renderLoginHtml,
} from "./dashboard.mjs";

const titles = new Map([
    ["bug", "Bug report"],
    ["feedback", "Feedback"],
    ["feature", "Feature suggestion"],
]);
const maxBodyBytes = 16 * 1024;
const maxImportBodyBytes = 128 * 1024;
const replyTtlSeconds = 60 * 60 * 24 * 60; // 60 days
const maxReplyQueryItems = 20;
const idPattern = /^[0-9a-f]{4}-[0-9a-f]{4}$/;

function bytesToHex(bytes) {
    return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function generateReportId() {
    const raw = bytesToHex(crypto.getRandomValues(new Uint8Array(4)));
    return `${raw.slice(0, 4)}-${raw.slice(4, 8)}`;
}

function generateReadToken() {
    return bytesToHex(crypto.getRandomValues(new Uint8Array(32)));
}

async function sha256Hex(value) {
    const data = new TextEncoder().encode(value);
    const digest = await crypto.subtle.digest("SHA-256", data);
    return bytesToHex(new Uint8Array(digest));
}

function jsonResponse(body, status = 200, extraHeaders = {}) {
    return new Response(JSON.stringify(body), {
        status,
        headers: {
            "Content-Type": "application/json",
            "Cache-Control": "no-store",
            ...extraHeaders,
        },
    });
}

function htmlResponse(html, status = 200, extraHeaders = {}) {
    return new Response(html, {
        status,
        headers: {
            "Content-Type": "text/html; charset=utf-8",
            "Content-Security-Policy": DASHBOARD_CSP,
            "X-Content-Type-Options": "nosniff",
            "Referrer-Policy": "no-referrer",
            "Cache-Control": "no-store",
            ...extraHeaders,
        },
    });
}

async function readJson(request, limitBytes = maxBodyBytes) {
    const reader = request.body?.getReader();
    if (!reader) return null;

    const decoder = new TextDecoder("utf-8", { fatal: true });
    let body = "";
    let size = 0;
    try {
        while (true) {
            const { done, value } = await reader.read();
            if (done) break;
            size += value.byteLength;
            if (size > limitBytes) {
                await reader.cancel();
                return null;
            }
            body += decoder.decode(value, { stream: true });
        }
        return JSON.parse(body + decoder.decode());
    } catch {
        return null;
    } finally {
        reader.releaseLock();
    }
}

function discordUrl(secret) {
    try {
        const url = new URL(secret);
        if (url.origin !== "https://discord.com" || url.username || url.password ||
            !/^\/api\/webhooks\/\d+\/[\w-]+$/.test(url.pathname)) return null;
        url.search = "?wait=true";
        url.hash = "";
        return url;
    } catch {
        return null;
    }
}

function checkJsonPost(request) {
    if (request.method !== "POST") {
        return new Response(null, { status: 405, headers: { Allow: "POST" } });
    }
    const contentType = request.headers.get("Content-Type")?.split(";", 1)[0].trim().toLowerCase();
    if (contentType !== "application/json") {
        return new Response(null, { status: 415 });
    }
    return null;
}

function isSecureRequest(request) {
    try {
        return new URL(request.url).protocol === "https:";
    } catch {
        return true;
    }
}

async function handleReport(request, env) {
    const bad = checkJsonPost(request);
    if (bad) return bad;

    const webhook = discordUrl(env.DISCORD_WEBHOOK_URL);
    if (!webhook) return new Response(null, { status: 503 });
    const address = request.headers.get("CF-Connecting-IP") ?? "unknown";
    if (!(await env.REPORT_LIMIT.limit({ key: address })).success) {
        return new Response(null, { status: 429, headers: { "Retry-After": "60" } });
    }

    const report = await readJson(request);
    const title = titles.get(report?.type);
    const message = typeof report?.message === "string" ? report.message.trim() : "";
    const version = report?.app_version;
    if (!title || !message || message.length > 2000 ||
        typeof version !== "string" || !/^[0-9A-Za-z.+-]{1,40}$/.test(version)) {
        return new Response(null, { status: 400 });
    }
    if (!(await env.CHANNEL_LIMIT.limit({ key: "reports" })).success) {
        return new Response(null, { status: 429, headers: { "Retry-After": "60" } });
    }

    const reportId = generateReportId();
    const readToken = generateReadToken();
    const footerText = env.FEEDBACK_REPLIES
        ? `Kaze ${version} • ID: ${reportId}`
        : `Kaze ${version}`;

    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 8000);
    try {
        const discord = await fetch(webhook.href, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
                allowed_mentions: { parse: [] },
                embeds: [{ title, description: message, footer: { text: footerText } }],
            }),
            redirect: "manual",
            signal: controller.signal,
        });
        const retryAfter = discord.headers.get("Retry-After") ?? "60";
        if (!discord.ok && discord.status !== 429) {
            let code;
            if (discord.headers.get("Content-Type")?.includes("application/json")) {
                const error = await discord.json().catch(() => null);
                if (typeof error?.code === "number") code = error.code;
            }
            console.warn("Discord rejected feedback", { status: discord.status, code });
        }
        if (!discord.bodyUsed) await discord.body?.cancel().catch(() => {});
        if (discord.status === 429) {
            return new Response(null, { status: 429, headers: { "Retry-After": retryAfter } });
        }
        if (!discord.ok) {
            return new Response(null, { status: 502 });
        }

        if (env.FEEDBACK_REPLIES) {
            const tokenHash = await sha256Hex(readToken);
            await env.FEEDBACK_REPLIES.put(
                `report:${reportId}`,
                JSON.stringify({ tokenHash, createdAt: Date.now() }),
                { expirationTtl: replyTtlSeconds },
            );
            return jsonResponse({ id: reportId, token: readToken }, 201);
        }
        return new Response(null, { status: 204 });
    } catch (error) {
        const name = error instanceof Error ? error.name : "Unknown";
        const detail = error instanceof Error ? error.message
            .replaceAll(webhook.pathname.split("/").at(-1), "[redacted]")
            .replace(/https?:\/\/[^\s"'<>]+/gi, "[redacted URL]")
            .slice(0, 160) : "";
        console.warn("Discord feedback request failed", { name, detail });
        return new Response(null, { status: 502 });
    } finally {
        clearTimeout(timeout);
    }
}

async function handleAdminReply(request, env) {
    const bad = checkJsonPost(request);
    if (bad) return bad;
    if (!env.FEEDBACK_REPLIES || !env.ADMIN_REPLY_SECRET) {
        return new Response(null, { status: 503 });
    }

    const auth = request.headers.get("Authorization") ?? "";
    const expected = `Bearer ${env.ADMIN_REPLY_SECRET}`;
    if (!constantTimeEqual(auth, expected)) {
        return new Response(null, { status: 401 });
    }

    const body = await readJson(request);
    const id = typeof body?.id === "string" ? body.id.trim().toLowerCase() : "";
    const message = typeof body?.message === "string" ? body.message.trim() : "";
    if (!idPattern.test(id) || !message || message.length > 2000) {
        return new Response(null, { status: 400 });
    }

    const existing = await env.FEEDBACK_REPLIES.get(`report:${id}`);
    if (!existing) {
        return jsonResponse({ error: "Report ID not found or expired." }, 404);
    }

    const repliedAt = Math.floor(Date.now() / 1000);
    await env.FEEDBACK_REPLIES.put(
        `reply:${id}`,
        JSON.stringify({ message, repliedAt }),
        { expirationTtl: replyTtlSeconds },
    );
    return jsonResponse({ ok: true, id, repliedAt }, 200);
}

async function handleFetchReplies(request, env) {
    const bad = checkJsonPost(request);
    if (bad) return bad;

    const address = request.headers.get("CF-Connecting-IP") ?? "unknown";
    if (!(await env.REPORT_LIMIT.limit({ key: address })).success) {
        return new Response(null, { status: 429, headers: { "Retry-After": "60" } });
    }
    if (!env.FEEDBACK_REPLIES) {
        return jsonResponse({ replies: [] }, 200);
    }

    const body = await readJson(request);
    const items = Array.isArray(body?.reports) ? body.reports.slice(0, maxReplyQueryItems) : null;
    if (!items) {
        return new Response(null, { status: 400 });
    }

    const replies = [];
    for (const item of items) {
        const id = typeof item?.id === "string" ? item.id.trim().toLowerCase() : "";
        const token = typeof item?.token === "string" ? item.token.trim().toLowerCase() : "";
        if (!idPattern.test(id) || !/^[0-9a-f]{64}$/.test(token)) continue;

        const recordRaw = await env.FEEDBACK_REPLIES.get(`report:${id}`);
        if (!recordRaw) continue;
        let record;
        try {
            record = JSON.parse(recordRaw);
        } catch {
            continue;
        }
        const tokenHash = await sha256Hex(token);
        if (!constantTimeEqual(tokenHash, record?.tokenHash)) continue;

        const replyRaw = await env.FEEDBACK_REPLIES.get(`reply:${id}`);
        if (!replyRaw) continue;
        try {
            const reply = JSON.parse(replyRaw);
            if (typeof reply?.message === "string" && typeof reply?.repliedAt === "number") {
                replies.push({ id, message: reply.message, repliedAt: reply.repliedAt });
            }
        } catch {
            continue;
        }
    }

    return jsonResponse({ replies }, 200);
}

async function handlePing(request, env, options = {}) {
    const bad = checkJsonPost(request);
    if (bad) return bad;

    const address = request.headers.get("CF-Connecting-IP") ?? "unknown";
    if (env.REPORT_LIMIT && !(await env.REPORT_LIMIT.limit({ key: address })).success) {
        return new Response(null, { status: 429, headers: { "Retry-After": "60" } });
    }

    const body = await readJson(request);
    const parsed = validatePingPayload(body);
    if (!parsed.ok) {
        return new Response(null, { status: 400 });
    }

    // Prefer D1 for atomic, deduplicated, date-bucketed analytics.
    if (env.DB) {
        try {
            await recordPingEventD1(env.DB, parsed.event, options.eventDate);
            return new Response(null, { status: 204 });
        } catch (err) {
            console.warn("D1 ping insert failed", { message: err instanceof Error ? err.message : String(err) });
            return new Response(null, { status: 500 });
        }
    }

    // Legacy KV fallback when D1 is not yet bound.
    if (!env.FEEDBACK_REPLIES) {
        return new Response(null, { status: 503 });
    }
    let raw = null;
    try {
        raw = await env.FEEDBACK_REPLIES.get(STATS_KV_KEY);
    } catch {
        return new Response(null, { status: 502 });
    }
    let stats = { installs: {}, versions: {} };
    if (raw) {
        try {
            const existing = JSON.parse(raw);
            if (existing && typeof existing === "object") {
                stats = {
                    installs: existing.installs && typeof existing.installs === "object" ? existing.installs : {},
                    versions: existing.versions && typeof existing.versions === "object" ? existing.versions : {},
                };
            }
        } catch {
            // Reset only if the stored aggregate object is corrupted.
        }
    }

    const ev = parsed.event;
    if (ev.event_type === "install") {
        if (!VERSION_PATTERN.test(ev.version)) return new Response(null, { status: 400 });
        stats.installs[ev.version] = (Number(stats.installs[ev.version]) || 0) + 1;
        stats.versions[ev.version] = (Number(stats.versions[ev.version]) || 0) + 1;
    } else {
        const from = ev.from_version || "unknown";
        const to = ev.version;
        if (from !== "unknown" && from !== to) {
            const prevCount = Number(stats.versions[from]) || 0;
            if (prevCount <= 1) delete stats.versions[from];
            else stats.versions[from] = prevCount - 1;
        }
        stats.versions[to] = (Number(stats.versions[to]) || 0) + 1;
    }

    await env.FEEDBACK_REPLIES.put(STATS_KV_KEY, JSON.stringify(stats));
    return new Response(null, { status: 204 });
}

async function handleStats(request, env, options = {}) {
    if (request.method !== "GET") {
        return new Response(null, { status: 405, headers: { Allow: "GET" } });
    }
    if (!env.STATS_SECRET && !(env.CF_ACCESS_TEAM_DOMAIN && env.CF_ACCESS_AUD)) {
        return new Response(null, { status: 503 });
    }

    const auth = await authorizeAdmin(request, env, options);
    if (!auth.ok) {
        return new Response(null, { status: 401 });
    }

    if (env.DB) {
        const stats = await getLegacyCompatibleStatsFromD1(env.DB);
        return jsonResponse(stats);
    }

    if (!env.FEEDBACK_REPLIES) {
        return new Response(null, { status: 503 });
    }
    const raw = await env.FEEDBACK_REPLIES.get(STATS_KV_KEY);
    let stats = { installs: {}, versions: {} };
    if (raw) {
        try {
            const parsed = JSON.parse(raw);
            stats = {
                installs: parsed?.installs && typeof parsed.installs === "object" ? parsed.installs : {},
                versions: parsed?.versions && typeof parsed.versions === "object" ? parsed.versions : {},
            };
        } catch {
            stats = { installs: {}, versions: {} };
        }
    }

    const totalKnownUsers = Object.values(stats.versions).reduce(
        (sum, n) => sum + (Number(n) || 0),
        0,
    );
    return jsonResponse({
        total_known_users: totalKnownUsers,
        versions: stats.versions,
        installs: stats.installs,
    });
}

async function handleLogin(request, env) {
    const bad = checkJsonPost(request);
    if (bad) return bad;
    if (!env.STATS_SECRET) {
        return jsonResponse({ error: "STATS_SECRET is not configured." }, 503);
    }
    const body = await readJson(request);
    const provided = typeof body?.secret === "string" ? body.secret : "";
    if (!constantTimeEqual(provided, env.STATS_SECRET)) {
        return jsonResponse({ error: "Unauthorized" }, 401);
    }
    const token = await createSessionToken(env.STATS_SECRET);
    return jsonResponse({ ok: true }, 200, {
        "Set-Cookie": buildSessionCookie(token, { secure: isSecureRequest(request) }),
    });
}

async function handleLogout(request) {
    if (request.method !== "POST") {
        return new Response(null, { status: 405, headers: { Allow: "POST" } });
    }
    return jsonResponse({ ok: true }, 200, {
        "Set-Cookie": clearSessionCookie({ secure: isSecureRequest(request) }),
    });
}

async function handleDashboard(request, env, options = {}) {
    if (request.method !== "GET") {
        return new Response(null, { status: 405, headers: { Allow: "GET" } });
    }
    const auth = await authorizeAdmin(request, env, options);
    if (!auth.ok) {
        return htmlResponse(renderLoginHtml(), 401);
    }
    return htmlResponse(renderDashboardHtml({ authMethod: auth.method }), 200);
}

async function handleAnalyticsApi(request, env, url, options = {}) {
    if (request.method !== "GET") {
        return new Response(null, { status: 405, headers: { Allow: "GET" } });
    }
    const auth = await authorizeAdmin(request, env, options);
    if (!auth.ok) {
        return jsonResponse({ error: "Unauthorized" }, 401);
    }
    if (!env.DB) {
        return jsonResponse({ error: "D1 database binding DB is not configured." }, 503);
    }
    const daysParam = Number.parseInt(url.searchParams.get("days") || "30", 10);
    const days = daysParam === 7 || daysParam === 90 ? daysParam : 30;
    const data = await computeDashboardAnalytics(env.DB, { days, now: options.now });
    return jsonResponse(data, 200);
}

async function handleGitHubReleasesApi(request, env, url, options = {}) {
    if (request.method !== "GET") {
        return new Response(null, { status: 405, headers: { Allow: "GET" } });
    }
    const auth = await authorizeAdmin(request, env, options);
    if (!auth.ok) {
        return jsonResponse({ error: "Unauthorized" }, 401);
    }
    if (!env.DB) {
        return jsonResponse({ error: "D1 database binding DB is not configured." }, 503);
    }
    const forceRefresh = url.searchParams.get("refresh") === "1";
    try {
        const result = await getGitHubReleasesCached(env.DB, {
            env,
            forceRefresh,
            fetchFn: options.fetchFn,
            nowUnix: options.nowUnix,
        });
        return jsonResponse(result, 200);
    } catch (err) {
        return jsonResponse({ error: err instanceof Error ? err.message : "Failed to fetch GitHub releases." }, 502);
    }
}

async function handleStoreAcquisitionsApi(request, env, options = {}) {
    const auth = await authorizeAdmin(request, env, options);
    if (!auth.ok) {
        return jsonResponse({ error: "Unauthorized" }, 401);
    }
    if (!env.DB) {
        return jsonResponse({ error: "D1 database binding DB is not configured." }, 503);
    }

    if (request.method === "GET") {
        const res = await env.DB
            .prepare("SELECT report_date, acquisitions, source, note FROM store_acquisitions ORDER BY report_date DESC")
            .all();
        const rows = res?.results ?? [];
        return jsonResponse({
            available: rows.length > 0,
            total_acquisitions: rows.length > 0 ? rows.reduce((s, r) => s + (Number(r.acquisitions) || 0), 0) : null,
            rows,
        });
    }

    const bad = checkJsonPost(request);
    if (bad) return bad;

    const body = await readJson(request, maxImportBodyBytes);
    const result = await importStoreAcquisitions(env.DB, body?.rows);
    if (!result.ok) {
        return jsonResponse({ error: result.error }, 400);
    }
    return jsonResponse({ ok: true, imported: result.imported }, 200);
}

async function handleMigrateKvApi(request, env, options = {}) {
    const bad = checkJsonPost(request);
    if (bad) return bad;
    const auth = await authorizeAdmin(request, env, options);
    if (!auth.ok) {
        return jsonResponse({ error: "Unauthorized" }, 401);
    }
    if (!env.DB) {
        return jsonResponse({ error: "D1 database binding DB is not configured." }, 503);
    }
    const result = await migrateKvBaselineToD1(env.DB, env.FEEDBACK_REPLIES, options.importedDate);
    return jsonResponse(result, 200);
}

export async function routeRequest(request, env, options = {}) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === "/report") return handleReport(request, env);
    if (path === "/replies") return handleFetchReplies(request, env);
    if (path === "/admin/reply") return handleAdminReply(request, env);
    if (path === "/ping") return handlePing(request, env, options);
    if (path === "/stats") return handleStats(request, env, options);
    if (path === "/dashboard" || path === "/dashboard/") return handleDashboard(request, env, options);
    if (path === "/api/auth/login") return handleLogin(request, env);
    if (path === "/api/auth/logout") return handleLogout(request);
    if (path === "/api/analytics") return handleAnalyticsApi(request, env, url, options);
    if (path === "/api/github-releases") return handleGitHubReleasesApi(request, env, url, options);
    if (path === "/api/store-acquisitions") return handleStoreAcquisitionsApi(request, env, options);
    if (path === "/api/admin/migrate-kv") return handleMigrateKvApi(request, env, options);
    return new Response(null, { status: 404 });
}

export default {
    async fetch(request, env) {
        return routeRequest(request, env);
    },
};
