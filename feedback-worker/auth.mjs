const SESSION_COOKIE_NAME = "kaze_analytics_session";
const SESSION_TTL_SECS = 60 * 60 * 12; // 12 hours
const JWKS_CACHE_TTL_MS = 60 * 60 * 1000; // 1 hour

let jwksCache = { teamDomain: null, fetchedAt: 0, keys: [] };

export function constantTimeEqual(a, b) {
    if (typeof a !== "string" || typeof b !== "string" || a.length !== b.length) {
        return false;
    }
    let diff = 0;
    for (let i = 0; i < a.length; i += 1) {
        diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
    }
    return diff === 0;
}

function bytesToHex(bytes) {
    return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function base64UrlDecode(str) {
    const padded = str.replaceAll("-", "+").replaceAll("_", "/").padEnd(Math.ceil(str.length / 4) * 4, "=");
    const bin = atob(padded);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i += 1) {
        out[i] = bin.charCodeAt(i);
    }
    return out;
}

async function hmacSha256Hex(secret, message) {
    const enc = new TextEncoder();
    const key = await crypto.subtle.importKey(
        "raw",
        enc.encode(secret),
        { name: "HMAC", hash: "SHA-256" },
        false,
        ["sign"],
    );
    const sig = await crypto.subtle.sign("HMAC", key, enc.encode(message));
    return bytesToHex(new Uint8Array(sig));
}

export async function createSessionToken(secret, nowUnix = Math.floor(Date.now() / 1000)) {
    const exp = nowUnix + SESSION_TTL_SECS;
    const payload = `v1.${exp}`;
    const sig = await hmacSha256Hex(secret, payload);
    return `${payload}.${sig}`;
}

export async function verifySessionToken(token, secret, nowUnix = Math.floor(Date.now() / 1000)) {
    if (typeof token !== "string" || !secret) return false;
    const parts = token.split(".");
    if (parts.length !== 3 || parts[0] !== "v1") return false;
    const exp = Number.parseInt(parts[1], 10);
    if (!Number.isFinite(exp) || exp <= nowUnix) return false;
    const expectedSig = await hmacSha256Hex(secret, `${parts[0]}.${parts[1]}`);
    return constantTimeEqual(parts[2], expectedSig);
}

function parseCookies(cookieHeader) {
    const map = new Map();
    if (!cookieHeader) return map;
    for (const part of cookieHeader.split(";")) {
        const idx = part.indexOf("=");
        if (idx === -1) continue;
        const k = part.slice(0, idx).trim();
        const v = part.slice(idx + 1).trim();
        if (k) map.set(k, v);
    }
    return map;
}

export function buildSessionCookie(token, { secure = true } = {}) {
    const flags = [
        `${SESSION_COOKIE_NAME}=${token}`,
        "HttpOnly",
        "SameSite=Strict",
        "Path=/",
        `Max-Age=${SESSION_TTL_SECS}`,
    ];
    if (secure) flags.push("Secure");
    return flags.join("; ");
}

export function clearSessionCookie({ secure = true } = {}) {
    const flags = [
        `${SESSION_COOKIE_NAME}=`,
        "HttpOnly",
        "SameSite=Strict",
        "Path=/",
        "Max-Age=0",
    ];
    if (secure) flags.push("Secure");
    return flags.join("; ");
}

async function fetchAccessJwks(teamDomain, fetchFn = fetch) {
    const now = Date.now();
    if (jwksCache.teamDomain === teamDomain && now - jwksCache.fetchedAt < JWKS_CACHE_TTL_MS && jwksCache.keys.length > 0) {
        return jwksCache.keys;
    }
    const resp = await fetchFn(`https://${teamDomain}/cdn-cgi/access/certs`);
    if (!resp.ok) return [];
    const data = await resp.json();
    const keys = Array.isArray(data?.keys) ? data.keys : [];
    jwksCache = { teamDomain, fetchedAt: now, keys };
    return keys;
}

/**
 * Verifies a Cloudflare Access JWT (`Cf-Access-Jwt-Assertion`) against the team's JWKS and AUD.
 */
export async function verifyCloudflareAccessJwt(token, env, fetchFn = fetch) {
    const teamDomain = typeof env.CF_ACCESS_TEAM_DOMAIN === "string" ? env.CF_ACCESS_TEAM_DOMAIN.trim() : "";
    const audience = typeof env.CF_ACCESS_AUD === "string" ? env.CF_ACCESS_AUD.trim() : "";
    if (!token || !teamDomain || !audience) return false;

    const parts = token.split(".");
    if (parts.length !== 3) return false;

    let header;
    let payload;
    try {
        header = JSON.parse(new TextDecoder().decode(base64UrlDecode(parts[0])));
        payload = JSON.parse(new TextDecoder().decode(base64UrlDecode(parts[1])));
    } catch {
        return false;
    }

    if (header?.alg !== "RS256" || typeof header?.kid !== "string") return false;
    const nowUnix = Math.floor(Date.now() / 1000);
    if (typeof payload?.exp !== "number" || payload.exp <= nowUnix) return false;
    if (typeof payload?.nbf === "number" && payload.nbf > nowUnix + 60) return false;
    const aud = payload?.aud;
    const audMatch = Array.isArray(aud) ? aud.includes(audience) : aud === audience;
    if (!audMatch) return false;

    const keys = await fetchAccessJwks(teamDomain, fetchFn);
    const jwk = keys.find((k) => k.kid === header.kid);
    if (!jwk) return false;

    try {
        const key = await crypto.subtle.importKey(
            "jwk",
            jwk,
            { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
            false,
            ["verify"],
        );
        const signingInput = new TextEncoder().encode(`${parts[0]}.${parts[1]}`);
        const signature = base64UrlDecode(parts[2]);
        return await crypto.subtle.verify("RSASSA-PKCS1-v1_5", key, signature, signingInput);
    } catch {
        return false;
    }
}

/**
 * Checks whether an admin/dashboard request is authenticated via:
 * 1) Verified Cloudflare Access JWT (preferred in production)
 * 2) Constant-time `Authorization: Bearer <STATS_SECRET>` (scripts, `check-kaze-stats.bat`, API clients)
 * 3) Valid `HttpOnly; SameSite=Strict` HMAC-signed session cookie (browser login gate)
 */
export async function authorizeAdmin(request, env, options = {}) {
    // Allow explicit test/dev bypass ONLY when explicitly injected by local dev server,
    // never via environment variables or headers.
    const accessJwt = request.headers.get("Cf-Access-Jwt-Assertion");
    if (accessJwt && env.CF_ACCESS_TEAM_DOMAIN && env.CF_ACCESS_AUD) {
        const ok = await verifyCloudflareAccessJwt(accessJwt, env, options.fetchFn);
        if (ok) return { ok: true, method: "cloudflare_access" };
    }

    if (env.STATS_SECRET) {
        const auth = request.headers.get("Authorization") ?? "";
        if (constantTimeEqual(auth, `Bearer ${env.STATS_SECRET}`)) {
            return { ok: true, method: "bearer" };
        }
        const cookies = parseCookies(request.headers.get("Cookie"));
        const sessionToken = cookies.get(SESSION_COOKIE_NAME);
        if (sessionToken && (await verifySessionToken(sessionToken, env.STATS_SECRET))) {
            return { ok: true, method: "session_cookie" };
        }
    }

    return { ok: false, method: null };
}
