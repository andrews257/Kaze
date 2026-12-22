const titles = new Map([
    ["bug", "Bug report"],
    ["feedback", "Feedback"],
    ["feature", "Feature suggestion"],
]);
const maxBodyBytes = 16 * 1024;
const replyTtlSeconds = 60 * 60 * 24 * 60; // 60 days
const maxReplyQueryItems = 20;
const idPattern = /^[0-9a-f]{4}-[0-9a-f]{4}$/;
const versionPattern = /^[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}(?:-[0-9A-Za-z.-]{1,24})?$/;
const statsKvKey = "stats:versions";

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

function constantTimeEqual(a, b) {
    if (typeof a !== "string" || typeof b !== "string" || a.length !== b.length) {
        return false;
    }
    let diff = 0;
    for (let i = 0; i < a.length; i += 1) {
        diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
    }
    return diff === 0;
}

function jsonResponse(body, status = 200, extraHeaders = {}) {
    return new Response(JSON.stringify(body), {
        status,
        headers: {
            "Content-Type": "application/json",
            ...extraHeaders,
        },
    });
}

async function readJson(request) {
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
            if (size > maxBodyBytes) {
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

async function handlePing(request, env) {
    const bad = checkJsonPost(request);
    if (bad) return bad;

    const address = request.headers.get("CF-Connecting-IP") ?? "unknown";
    if (!(await env.REPORT_LIMIT.limit({ key: address })).success) {
        return new Response(null, { status: 429, headers: { "Retry-After": "60" } });
    }
    if (!env.FEEDBACK_REPLIES) {
        return new Response(null, { status: 503 });
    }

    const body = await readJson(request);
    const event = body?.event;
    if (event !== "install" && event !== "update") {
        return new Response(null, { status: 400 });
    }

    let raw = null;
    try {
        raw = await env.FEEDBACK_REPLIES.get(statsKvKey);
    } catch {
        return new Response(null, { status: 502 });
    }
    let stats = { installs: {}, versions: {} };
    if (raw) {
        try {
            const parsed = JSON.parse(raw);
            if (parsed && typeof parsed === "object") {
                stats = {
                    installs: parsed.installs && typeof parsed.installs === "object" ? parsed.installs : {},
                    versions: parsed.versions && typeof parsed.versions === "object" ? parsed.versions : {},
                };
            }
        } catch {
            // Reset only if the stored aggregate object is corrupted.
        }
    }

    if (event === "install") {
        const version = typeof body?.version === "string" ? body.version.trim() : "";
        if (!versionPattern.test(version)) {
            return new Response(null, { status: 400 });
        }
        stats.installs[version] = (Number(stats.installs[version]) || 0) + 1;
        stats.versions[version] = (Number(stats.versions[version]) || 0) + 1;
    } else {
        const from = typeof body?.from === "string" ? body.from.trim() : "";
        const to = typeof body?.to === "string" ? body.to.trim() : "";
        if (!versionPattern.test(to) || (from !== "unknown" && !versionPattern.test(from))) {
            return new Response(null, { status: 400 });
        }
        if (from !== "unknown" && from !== to) {
            const prevCount = Number(stats.versions[from]) || 0;
            if (prevCount <= 1) {
                delete stats.versions[from];
            } else {
                stats.versions[from] = prevCount - 1;
            }
        }
        stats.versions[to] = (Number(stats.versions[to]) || 0) + 1;
    }

    await env.FEEDBACK_REPLIES.put(statsKvKey, JSON.stringify(stats));
    return new Response(null, { status: 204 });
}

async function handleStats(request, env) {
    if (request.method !== "GET") {
        return new Response(null, { status: 405, headers: { Allow: "GET" } });
    }
    if (!env.FEEDBACK_REPLIES || !env.STATS_SECRET) {
        return new Response(null, { status: 503 });
    }

    const auth = request.headers.get("Authorization") ?? "";
    const expected = `Bearer ${env.STATS_SECRET}`;
    if (!constantTimeEqual(auth, expected)) {
        return new Response(null, { status: 401 });
    }

    const raw = await env.FEEDBACK_REPLIES.get(statsKvKey);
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

export default {
    async fetch(request, env) {
        const path = new URL(request.url).pathname;
        if (path === "/report") return handleReport(request, env);
        if (path === "/replies") return handleFetchReplies(request, env);
        if (path === "/admin/reply") return handleAdminReply(request, env);
        if (path === "/ping") return handlePing(request, env);
        if (path === "/stats") return handleStats(request, env);
        return new Response(null, { status: 404 });
    },
};
