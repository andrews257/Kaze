const titles = new Map([
    ["bug", "Bug report"],
    ["feedback", "Feedback"],
    ["feature", "Feature suggestion"],
]);
const maxBodyBytes = 16 * 1024;

async function readReport(request) {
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

export default {
    async fetch(request, env) {
        if (new URL(request.url).pathname !== "/report") return new Response(null, { status: 404 });
        if (request.method !== "POST") {
            return new Response(null, { status: 405, headers: { Allow: "POST" } });
        }
        const contentType = request.headers.get("Content-Type")?.split(";", 1)[0].trim().toLowerCase();
        if (contentType !== "application/json") return new Response(null, { status: 415 });

        const webhook = discordUrl(env.DISCORD_WEBHOOK_URL);
        if (!webhook) return new Response(null, { status: 503 });
        const address = request.headers.get("CF-Connecting-IP") ?? "unknown";
        if (!(await env.REPORT_LIMIT.limit({ key: address })).success) {
            return new Response(null, { status: 429, headers: { "Retry-After": "60" } });
        }

        const report = await readReport(request);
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

        const controller = new AbortController();
        const timeout = setTimeout(() => controller.abort(), 8000);
        try {
            const discord = await fetch(webhook.href, {
                method: "POST",
                headers: { "Content-Type": "application/json" },
                body: JSON.stringify({
                    allowed_mentions: { parse: [] },
                    embeds: [{ title, description: message, footer: { text: `Kaze ${version}` } }],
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
            return new Response(null, { status: discord.ok ? 204 : 502 });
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
    },
};
