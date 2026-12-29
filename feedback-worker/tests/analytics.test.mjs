import test from "node:test";
import assert from "node:assert/strict";
import { routeRequest } from "../worker.mjs";
import {
    STATS_KV_KEY,
    isInstallerAsset,
    validatePingPayload,
} from "../analytics.mjs";
import { createMemoryKv, createSqliteD1, allowAllRateLimit } from "./sqlite-d1.mjs";

const SECRET = "test-stats-secret-9f8e7d6c5b4a";
const BASE_URL = "https://kaze-feedback.example.workers.dev";

function makeEnv(overrides = {}) {
    return {
        DB: createSqliteD1(),
        FEEDBACK_REPLIES: createMemoryKv(),
        REPORT_LIMIT: allowAllRateLimit(),
        CHANNEL_LIMIT: allowAllRateLimit(),
        STATS_SECRET: SECRET,
        ...overrides,
    };
}

function postJson(path, body, headers = {}) {
    return new Request(`${BASE_URL}${path}`, {
        method: "POST",
        headers: {
            "Content-Type": "application/json",
            ...headers,
        },
        body: JSON.stringify(body),
    });
}

function getReq(path, headers = {}) {
    return new Request(`${BASE_URL}${path}`, {
        method: "GET",
        headers,
    });
}

test("records fresh installs, normal updates, unknown previous versions, and deduplicates retries", async () => {
    const env = makeEnv();
    const id1 = "11112222333344445555666677778888";
    const id2 = "aaaabbbbccccddddeeeeffff00001111";
    const id3 = "99998888777766665555444433332222";

    // Fresh install
    let r = await routeRequest(
        postJson("/ping", { event: "install", version: "0.3.3", event_id: id1, channel: "github" }),
        env,
        { eventDate: "2026-12-20" },
    );
    assert.equal(r.status, 204);

    // Duplicate retry of exact same event_id
    r = await routeRequest(
        postJson("/ping", { event: "install", version: "0.3.3", event_id: id1, channel: "github" }),
        env,
        { eventDate: "2026-12-21" },
    );
    assert.equal(r.status, 204);

    // Normal update 0.3.3 -> 0.4.0
    r = await routeRequest(
        postJson("/ping", { event: "update", from: "0.3.3", to: "0.4.0", event_id: id2, channel: "github" }),
        env,
        { eventDate: "2026-12-22" },
    );
    assert.equal(r.status, 204);

    // Retry of update
    r = await routeRequest(
        postJson("/ping", { event: "update", from: "0.3.3", to: "0.4.0", event_id: id2, channel: "github" }),
        env,
        { eventDate: "2026-12-22" },
    );
    assert.equal(r.status, 204);

    // Update from unknown previous version (Microsoft Store build)
    r = await routeRequest(
        postJson("/ping", { event: "update", from: "unknown", to: "0.4.0", event_id: id3, channel: "microsoft_store" }),
        env,
        { eventDate: "2026-12-23" },
    );
    assert.equal(r.status, 204);

    const statsRes = await routeRequest(getReq("/stats", { Authorization: `Bearer ${SECRET}` }), env);
    assert.equal(statsRes.status, 200);
    const stats = await statsRes.json();
    assert.deepEqual(stats, {
        total_known_users: 2,
        versions: { "0.4.0": 2 },
        installs: { "0.3.3": 1 },
    });

    const analyticsRes = await routeRequest(
        getReq("/api/analytics?days=30", { Authorization: `Bearer ${SECRET}` }),
        env,
        { now: new Date("2026-12-29T12:00:00Z") },
    );
    assert.equal(analyticsRes.status, 200);
    const data = await analyticsRes.json();
    assert.equal(data.kpis.total_fresh_installs, 1);
    assert.equal(data.kpis.total_recorded_updates, 2);
    assert.equal(data.kpis.unknown_origin_updates, 1);
    assert.equal(data.kpis.estimated_install_population, 2);
    assert.equal(data.kpis.deduplicated_events_count, 3);
    assert.equal(data.kpis.legacy_events_count, 0);
    assert.equal(data.channels.github.installs, 1);
    assert.equal(data.channels.github.updates, 1);
    assert.equal(data.channels.microsoft_store.updates, 1);
    assert.equal(data.migrations.length, 2);
});

test("handles concurrent duplicate and distinct writes atomically", async () => {
    const env = makeEnv();
    const sharedId = "deadbeefcafebabe0123456789abcdef";
    const requests = [
        postJson("/ping", { event: "install", version: "0.4.0", event_id: sharedId, channel: "github" }),
        postJson("/ping", { event: "install", version: "0.4.0", event_id: sharedId, channel: "github" }),
        postJson("/ping", { event: "install", version: "0.4.0", event_id: sharedId, channel: "github" }),
        postJson("/ping", { event: "install", version: "0.4.0", event_id: "00000000000000000000000000000001", channel: "github" }),
        postJson("/ping", { event: "install", version: "0.4.0", event_id: "00000000000000000000000000000002", channel: "github" }),
    ];

    const responses = await Promise.all(
        requests.map((req) => routeRequest(req, env, { eventDate: "2026-12-29" })),
    );
    assert.ok(responses.every((r) => r.status === 204));

    const stats = await (
        await routeRequest(getReq("/stats", { Authorization: `Bearer ${SECRET}` }), env)
    ).json();
    assert.equal(stats.installs["0.4.0"], 3);
    assert.equal(stats.total_known_users, 3);
});

test("supports legacy v1 payloads and flags them distinctly", async () => {
    const env = makeEnv();
    const r = await routeRequest(
        postJson("/ping", { event: "install", version: "0.3.2" }),
        env,
        { eventDate: "2026-12-29" },
    );
    assert.equal(r.status, 204);

    const data = await (
        await routeRequest(getReq("/api/analytics?days=7", { Authorization: `Bearer ${SECRET}` }), env, {
            now: new Date("2026-12-29T12:00:00Z"),
        })
    ).json();
    assert.equal(data.kpis.legacy_events_count, 1);
    assert.equal(data.kpis.deduplicated_events_count, 0);
    assert.equal(data.recent_events[0].is_legacy, true);
    assert.equal(data.recent_events[0].channel, "unknown");
});

test("rejects invalid ping payloads without mutating database", async () => {
    const env = makeEnv();
    const badPayloads = [
        { event: "launch", version: "0.4.0" },
        { event: "install", version: "bad version!" },
        { event: "install", version: "0.4.0", event_id: "too-short" },
        { event: "install", version: "0.4.0", channel: "steam" },
        { event: "update", from: "../0.3", to: "0.4.0" },
        null,
    ];

    for (const payload of badPayloads) {
        const res = await routeRequest(postJson("/ping", payload), env);
        assert.equal(res.status, 400);
    }

    const wrongMethod = await routeRequest(getReq("/ping"), env);
    assert.equal(wrongMethod.status, 405);

    const countRow = await env.DB.prepare("SELECT COUNT(*) AS cnt FROM ping_events").first();
    assert.equal(Number(countRow.cnt), 0);
    assert.equal(validatePingPayload("not-an-object").ok, false);
});

test("KV baseline migration is idempotent, preserves KV, and never invents dates or updates", async () => {
    const legacySnapshot = JSON.stringify({
        installs: { "0.2.0": 4, "0.3.0": 10, "0.3.3": 6 },
        versions: { "0.2.0": 1, "0.3.0": 5, "0.3.3": 14 },
    });
    const env = makeEnv({
        FEEDBACK_REPLIES: createMemoryKv({ [STATS_KV_KEY]: legacySnapshot }),
    });

    const first = await (
        await routeRequest(postJson("/api/admin/migrate-kv", {}, { Authorization: `Bearer ${SECRET}` }), env, {
            importedDate: "2026-12-28",
        })
    ).json();
    assert.equal(first.status, "migrated");
    assert.equal(first.migrated, true);
    assert.equal(first.baseline.total_installs, 20);
    assert.equal(first.baseline.total_versions_sum, 20);

    // Second run must be a no-op
    const second = await (
        await routeRequest(postJson("/api/admin/migrate-kv", {}, { Authorization: `Bearer ${SECRET}` }), env, {
            importedDate: "2026-12-29",
        })
    ).json();
    assert.equal(second.status, "already_migrated");
    assert.equal(second.migrated, false);

    // Original KV key must still exist untouched
    assert.equal(await env.FEEDBACK_REPLIES.get(STATS_KV_KEY), legacySnapshot);

    // Add one new post-migration update from 0.3.3 -> 0.4.0
    await routeRequest(
        postJson("/ping", {
            event: "update",
            from: "0.3.3",
            to: "0.4.0",
            event_id: "1234567890abcdef1234567890abcdef",
            channel: "github",
        }),
        env,
        { eventDate: "2026-12-29" },
    );

    const data = await (
        await routeRequest(getReq("/api/analytics?days=30", { Authorization: `Bearer ${SECRET}` }), env, {
            now: new Date("2026-12-29T12:00:00Z"),
        })
    ).json();

    assert.equal(data.kpis.total_fresh_installs, 20);
    assert.equal(data.kpis.total_recorded_updates, 1); // no invented historical updates
    assert.equal(data.kpis.estimated_install_population, 20);
    const v040 = data.version_distribution.find((v) => v.version === "0.4.0");
    const v033 = data.version_distribution.find((v) => v.version === "0.3.3");
    assert.equal(v040.count, 1);
    assert.equal(v033.count, 13);

    // Series should contain ONLY the 1 real D1 event, not invented historical rows
    const sumSeriesInstalls = data.series.reduce((s, p) => s + p.installs, 0);
    const sumSeriesUpdates = data.series.reduce((s, p) => s + p.updates, 0);
    assert.equal(sumSeriesInstalls, 0);
    assert.equal(sumSeriesUpdates, 1);
});

test("blocks unauthorized access and never leaks STATS_SECRET in HTML", async () => {
    const env = makeEnv();

    // Dashboard unauthenticated returns login gate (401) with no secret inside
    const dashUnauth = await routeRequest(getReq("/dashboard"), env);
    assert.equal(dashUnauth.status, 401);
    const loginHtml = await dashUnauth.text();
    assert.ok(!loginHtml.includes(SECRET));

    // API endpoints unauthenticated return 401
    for (const path of ["/stats", "/api/analytics", "/api/github-releases", "/api/store-acquisitions"]) {
        const res = await routeRequest(getReq(path), env);
        assert.equal(res.status, 401);
    }
    const migrateUnauth = await routeRequest(postJson("/api/admin/migrate-kv", {}), env);
    assert.equal(migrateUnauth.status, 401);

    // Wrong secret rejected
    const badLogin = await routeRequest(postJson("/api/auth/login", { secret: "wrong" }), env);
    assert.equal(badLogin.status, 401);

    // Valid login sets HttpOnly SameSite=Strict cookie
    const goodLogin = await routeRequest(postJson("/api/auth/login", { secret: SECRET }), env);
    assert.equal(goodLogin.status, 200);
    const setCookie = goodLogin.headers.get("Set-Cookie") || "";
    assert.ok(setCookie.includes("HttpOnly"));
    assert.ok(setCookie.includes("SameSite=Strict"));
    assert.ok(setCookie.includes("Secure"));

    const cookiePair = setCookie.split(";")[0];
    const dashAuth = await routeRequest(getReq("/dashboard", { Cookie: cookiePair }), env);
    assert.equal(dashAuth.status, 200);
    const dashHtml = await dashAuth.text();
    assert.ok(!dashHtml.includes(SECRET));
    assert.ok(dashHtml.includes("Kaze Analytics"));

    // Session cookie authorizes /api/analytics
    const apiAuth = await routeRequest(getReq("/api/analytics?days=7", { Cookie: cookiePair }), env);
    assert.equal(apiAuth.status, 200);
});

test("filters out checksums and source archives from GitHub releases and caches responses", async () => {
    assert.equal(isInstallerAsset("Kaze-Setup-v0.4.0.exe"), true);
    assert.equal(isInstallerAsset("Kaze-Store-v0.4.0.msix"), true);
    assert.equal(isInstallerAsset("Kaze-Setup-v0.4.0.exe.sha256"), false);
    assert.equal(isInstallerAsset("checksums.txt"), false);
    assert.equal(isInstallerAsset("Kaze-v0.4.0.exe.sig"), false);
    assert.equal(isInstallerAsset("kaze-source.zip"), false);

    const env = makeEnv();
    let fetchCalls = 0;
    const fakeFetch = async () => {
        fetchCalls += 1;
        return new Response(
            JSON.stringify([
                {
                    tag_name: "v0.4.0",
                    published_at: "2026-12-27T10:00:00Z",
                    prerelease: false,
                    draft: false,
                    assets: [
                        { name: "Kaze-Setup-v0.4.0.exe", download_count: 142, size: 5000000 },
                        { name: "Kaze-Setup-v0.4.0.exe.sha256", download_count: 99, size: 90 },
                    ],
                },
            ]),
            { status: 200, headers: { "Content-Type": "application/json" } },
        );
    };

    const first = await (
        await routeRequest(
            getReq("/api/github-releases", { Authorization: `Bearer ${SECRET}` }),
            env,
            { fetchFn: fakeFetch, nowUnix: 10000 },
        )
    ).json();
    assert.equal(first.source, "github_api");
    assert.equal(first.total_installer_downloads, 142);
    assert.equal(fetchCalls, 1);

    // Second request within TTL hits cache without calling GitHub API
    const second = await (
        await routeRequest(
            getReq("/api/github-releases", { Authorization: `Bearer ${SECRET}` }),
            env,
            { fetchFn: fakeFetch, nowUnix: 10500 },
        )
    ).json();
    assert.equal(second.source, "cache");
    assert.equal(second.total_installer_downloads, 142);
    assert.equal(fetchCalls, 1);
});

test("imports Microsoft Store acquisitions separately from Worker pings and downloads", async () => {
    const env = makeEnv();
    const res = await routeRequest(
        postJson(
            "/api/store-acquisitions",
            {
                rows: [
                    { date: "2026-12-28", acquisitions: 12, source: "partner_center" },
                    { date: "2026-12-29", acquisitions: 8, source: "partner_center" },
                ],
            },
            { Authorization: `Bearer ${SECRET}` },
        ),
        env,
    );
    assert.equal(res.status, 200);
    const body = await res.json();
    assert.equal(body.imported, 2);

    const data = await (
        await routeRequest(getReq("/api/analytics?days=7", { Authorization: `Bearer ${SECRET}` }), env, {
            now: new Date("2026-12-29T12:00:00Z"),
        })
    ).json();
    assert.equal(data.store_acquisitions.available, true);
    assert.equal(data.store_acquisitions.total_acquisitions, 20);
    // Worker pings must stay 0 (never conflated with Store acquisitions)
    assert.equal(data.kpis.total_fresh_installs, 0);
});

test("computes accurate 7/30/90-day series and release performance windows", async () => {
    const env = makeEnv();
    await env.DB.prepare(
        `INSERT INTO github_release_cache (tag_name, published_date, prerelease, installer_downloads, assets_json, fetched_at_unix)
         VALUES ('v0.4.0', '2026-12-24', 0, 210, '[]', 1000)`,
    ).run();

    // Day 0 of v0.4.0 (2026-12-24): 2 installs, 1 update
    await routeRequest(postJson("/ping", { event: "install", version: "0.4.0", event_id: "a1000000000000000000000000000001", channel: "github" }), env, { eventDate: "2026-12-24" });
    await routeRequest(postJson("/ping", { event: "install", version: "0.4.0", event_id: "a1000000000000000000000000000002", channel: "github" }), env, { eventDate: "2026-12-24" });
    await routeRequest(postJson("/ping", { event: "update", from: "0.3.3", to: "0.4.0", event_id: "a1000000000000000000000000000003", channel: "github" }), env, { eventDate: "2026-12-24" });
    // Day 3 (2026-12-27): 1 install, 2 updates
    await routeRequest(postJson("/ping", { event: "install", version: "0.4.0", event_id: "a1000000000000000000000000000004", channel: "microsoft_store" }), env, { eventDate: "2026-12-27" });
    await routeRequest(postJson("/ping", { event: "update", from: "0.3.3", to: "0.4.0", event_id: "a1000000000000000000000000000005", channel: "github" }), env, { eventDate: "2026-12-27" });
    await routeRequest(postJson("/ping", { event: "update", from: "0.3.2", to: "0.4.0", event_id: "a1000000000000000000000000000006", channel: "github" }), env, { eventDate: "2026-12-27" });
    // Pre-window event (2026-12-10) should contribute to cumulative offset on 7-day filter
    await routeRequest(postJson("/ping", { event: "install", version: "0.3.3", event_id: "a1000000000000000000000000000007", channel: "github" }), env, { eventDate: "2026-12-10" });

    const data7 = await (
        await routeRequest(getReq("/api/analytics?days=7", { Authorization: `Bearer ${SECRET}` }), env, {
            now: new Date("2026-12-29T12:00:00Z"),
        })
    ).json();
    assert.equal(data7.series.length, 7);
    assert.equal(data7.series[0].cumulative_installs, 1); // pre-window install offset
    assert.equal(data7.series[6].cumulative_installs, 4);
    assert.equal(data7.series[6].cumulative_updates, 3);

    const v040Perf = data7.release_performance.find((r) => r.version === "0.4.0");
    assert.equal(v040Perf.day0_installs, 2);
    assert.equal(v040Perf.day0_updates, 1);
    assert.equal(v040Perf.first7d_installs, 3);
    assert.equal(v040Perf.first7d_updates, 3);
    assert.equal(v040Perf.window_status, "in_progress");
    assert.equal(v040Perf.github_installer_downloads, 210);
});
