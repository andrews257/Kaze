export const VERSION_PATTERN = /^[0-9]{1,4}\.[0-9]{1,4}\.[0-9]{1,4}(?:-[0-9A-Za-z.-]{1,24})?$/;
export const EVENT_ID_PATTERN = /^[0-9A-Za-z_-]{16,64}$/;
export const DATE_PATTERN = /^\d{4}-\d{2}-\d{2}$/;
export const ALLOWED_CHANNELS = new Set(["github", "microsoft_store", "unknown"]);
export const STATS_KV_KEY = "stats:versions";
export const GITHUB_REPO = "andrews257/Kaze";
export const GITHUB_CACHE_TTL_SECS = 1800; // 30 minutes

const CHECKSUM_OR_NON_INSTALLER_PATTERN =
    /(?:\.sha256|\.sha512|\.sha1|\.md5|\.sig|\.asc|\.sum|\.txt|\.json|\.yml|\.yaml|checksum|shasum|sha256sums|source(?:\.zip|\.tar\.gz))$/i;
const INSTALLER_ASSET_PATTERN = /\.(?:exe|msi|msix|msixbundle|appx|appxbundle|zip)$/i;

export function utcToday(now = new Date()) {
    return now.toISOString().slice(0, 10);
}

export function addUtcDays(dateStr, deltaDays) {
    const [y, m, d] = dateStr.split("-").map(Number);
    const dt = new Date(Date.UTC(y, m - 1, d + deltaDays));
    return dt.toISOString().slice(0, 10);
}

export function diffUtcDays(fromDateStr, toDateStr) {
    const [fy, fm, fd] = fromDateStr.split("-").map(Number);
    const [ty, tm, td] = toDateStr.split("-").map(Number);
    const fromMs = Date.UTC(fy, fm - 1, fd);
    const toMs = Date.UTC(ty, tm - 1, td);
    return Math.round((toMs - fromMs) / 86400000);
}

export function normalizeVersion(raw) {
    if (typeof raw !== "string") return null;
    const trimmed = raw.trim().replace(/^v/i, "");
    return VERSION_PATTERN.test(trimmed) ? trimmed : null;
}

export function compareVersions(a, b) {
    const parse = (v) => {
        const clean = String(v).replace(/^v/i, "");
        const [core, pre = ""] = clean.split("-", 2);
        const nums = core.split(".").map((n) => Number.parseInt(n, 10) || 0);
        return { nums: [nums[0] || 0, nums[1] || 0, nums[2] || 0], pre };
    };
    const pa = parse(a);
    const pb = parse(b);
    for (let i = 0; i < 3; i += 1) {
        if (pa.nums[i] !== pb.nums[i]) return pa.nums[i] - pb.nums[i];
    }
    if (pa.pre === pb.pre) return 0;
    if (!pa.pre) return 1;
    if (!pb.pre) return -1;
    return pa.pre.localeCompare(pb.pre);
}

export function isInstallerAsset(assetName) {
    if (typeof assetName !== "string") return false;
    const name = assetName.trim();
    if (!name) return false;
    if (CHECKSUM_OR_NON_INSTALLER_PATTERN.test(name)) return false;
    return INSTALLER_ASSET_PATTERN.test(name);
}

/**
 * Validates and normalizes an incoming POST /ping payload.
 * Supports both new v2 events (with random per-event `event_id` and `channel`)
 * and legacy v1 payloads (where deduplication cannot be guaranteed).
 */
export function validatePingPayload(body) {
    if (!body || typeof body !== "object" || Array.isArray(body)) {
        return { ok: false, error: "Invalid JSON object." };
    }

    const eventType = body.event;
    if (eventType !== "install" && eventType !== "update") {
        return { ok: false, error: "Event must be 'install' or 'update'." };
    }

    const hasEventId = body.event_id !== undefined && body.event_id !== null && body.event_id !== "";
    let eventId = null;
    if (hasEventId) {
        if (typeof body.event_id !== "string" || !EVENT_ID_PATTERN.test(body.event_id.trim())) {
            return { ok: false, error: "Invalid event_id format." };
        }
        eventId = body.event_id.trim();
    }

    let channel = "unknown";
    if (body.channel !== undefined && body.channel !== null && body.channel !== "") {
        if (typeof body.channel !== "string") {
            return { ok: false, error: "Invalid channel." };
        }
        const normalized = body.channel.trim().toLowerCase();
        if (!ALLOWED_CHANNELS.has(normalized)) {
            return { ok: false, error: "Unsupported distribution channel." };
        }
        channel = normalized;
    }

    const isLegacy = eventId === null ? 1 : 0;

    if (eventType === "install") {
        const version = typeof body.version === "string" ? body.version.trim() : "";
        if (!VERSION_PATTERN.test(version)) {
            return { ok: false, error: "Invalid version format." };
        }
        return {
            ok: true,
            event: {
                event_id: eventId,
                event_type: "install",
                version,
                from_version: null,
                channel,
                is_legacy: isLegacy,
            },
        };
    }

    const rawFrom = typeof body.from === "string" ? body.from.trim() : "";
    const to = typeof body.to === "string" ? body.to.trim() : "";
    if (!VERSION_PATTERN.test(to) || (rawFrom !== "unknown" && !VERSION_PATTERN.test(rawFrom))) {
        return { ok: false, error: "Invalid update version range." };
    }
    return {
        ok: true,
        event: {
            event_id: eventId,
            event_type: "update",
            version: to,
            from_version: rawFrom,
            channel,
            is_legacy: isLegacy,
        },
    };
}

/**
 * Atomically records a validated ping event into D1.
 * Duplicate `event_id` submissions are ignored via UNIQUE constraint and reported as `duplicate: true`.
 */
export async function recordPingEventD1(db, validatedEvent, eventDate = utcToday()) {
    if (validatedEvent.event_id) {
        const result = await db
            .prepare(
                `INSERT OR IGNORE INTO ping_events
                 (event_id, event_type, version, from_version, event_date, channel, is_legacy)
                 VALUES (?, ?, ?, ?, ?, ?, 0)`,
            )
            .bind(
                validatedEvent.event_id,
                validatedEvent.event_type,
                validatedEvent.version,
                validatedEvent.from_version,
                eventDate,
                validatedEvent.channel,
            )
            .run();
        const changes = Number(result?.meta?.changes ?? 0);
        return { inserted: changes > 0, duplicate: changes === 0, event_date: eventDate };
    }

    const result = await db
        .prepare(
            `INSERT INTO ping_events
             (event_id, event_type, version, from_version, event_date, channel, is_legacy)
             VALUES (NULL, ?, ?, ?, ?, ?, 1)`,
        )
        .bind(
            validatedEvent.event_type,
            validatedEvent.version,
            validatedEvent.from_version,
            eventDate,
            validatedEvent.channel,
        )
        .run();
    return { inserted: Number(result?.meta?.changes ?? 1) > 0, duplicate: false, event_date: eventDate };
}

/**
 * Idempotently imports the legacy Workers KV `stats:versions` snapshot into D1.
 * Never deletes KV data, never double-counts on rerun, and never invents historical dates or update counts.
 */
export async function migrateKvBaselineToD1(db, kvNamespace, importedDate = utcToday()) {
    const existing = await db
        .prepare("SELECT id, imported_date, total_installs, total_versions_sum FROM legacy_kv_baseline WHERE id = 1")
        .first();
    if (existing) {
        return {
            status: "already_migrated",
            migrated: false,
            baseline: {
                imported_date: existing.imported_date,
                total_installs: Number(existing.total_installs) || 0,
                total_versions_sum: Number(existing.total_versions_sum) || 0,
            },
        };
    }

    if (!kvNamespace) {
        return { status: "kv_unavailable", migrated: false, baseline: null };
    }

    const raw = await kvNamespace.get(STATS_KV_KEY);
    if (!raw) {
        return { status: "no_kv_data", migrated: false, baseline: null };
    }

    let parsed;
    try {
        parsed = JSON.parse(raw);
    } catch {
        return { status: "invalid_kv_json", migrated: false, baseline: null };
    }

    const installs = parsed?.installs && typeof parsed.installs === "object" && !Array.isArray(parsed.installs)
        ? parsed.installs
        : {};
    const versions = parsed?.versions && typeof parsed.versions === "object" && !Array.isArray(parsed.versions)
        ? parsed.versions
        : {};

    const allVersions = new Set([...Object.keys(installs), ...Object.keys(versions)]);
    let totalInstalls = 0;
    let totalVersionsSum = 0;
    const rows = [];

    for (const version of allVersions) {
        if (!VERSION_PATTERN.test(version)) continue;
        const inst = Math.max(0, Math.floor(Number(installs[version]) || 0));
        const curr = Math.max(0, Math.floor(Number(versions[version]) || 0));
        if (inst === 0 && curr === 0) continue;
        totalInstalls += inst;
        totalVersionsSum += curr;
        rows.push({ version, installs: inst, current_count: curr });
    }

    const statements = [
        db.prepare(
            `INSERT OR IGNORE INTO legacy_kv_baseline
             (id, imported_date, total_installs, total_versions_sum, raw_snapshot_json)
             VALUES (1, ?, ?, ?, ?)`,
        ).bind(importedDate, totalInstalls, totalVersionsSum, raw),
        ...rows.map((r) =>
            db.prepare(
                `INSERT OR IGNORE INTO legacy_version_counts (version, installs, current_count)
                 VALUES (?, ?, ?)`,
            ).bind(r.version, r.installs, r.current_count),
        ),
    ];

    const batchResults = await db.batch(statements);
    const baselineInserted = Number(batchResults?.[0]?.meta?.changes ?? 0) > 0;

    if (!baselineInserted) {
        const current = await db
            .prepare("SELECT imported_date, total_installs, total_versions_sum FROM legacy_kv_baseline WHERE id = 1")
            .first();
        return {
            status: "already_migrated",
            migrated: false,
            baseline: current
                ? {
                    imported_date: current.imported_date,
                    total_installs: Number(current.total_installs) || 0,
                    total_versions_sum: Number(current.total_versions_sum) || 0,
                }
                : null,
        };
    }

    return {
        status: "migrated",
        migrated: true,
        baseline: {
            imported_date: importedDate,
            total_installs: totalInstalls,
            total_versions_sum: totalVersionsSum,
            version_rows: rows.length,
        },
    };
}

/**
 * Computes version totals by starting with the legacy KV baseline and replaying D1 events in order.
 */
function aggregateVersionState(legacyRows, events) {
    const installsByVersion = Object.create(null);
    const currentByVersion = Object.create(null);

    for (const row of legacyRows) {
        const v = String(row.version);
        const inst = Math.max(0, Number(row.installs) || 0);
        const curr = Math.max(0, Number(row.current_count) || 0);
        if (inst > 0) installsByVersion[v] = inst;
        if (curr > 0) currentByVersion[v] = curr;
    }

    for (const ev of events) {
        if (ev.event_type === "install") {
            installsByVersion[ev.version] = (installsByVersion[ev.version] || 0) + 1;
            currentByVersion[ev.version] = (currentByVersion[ev.version] || 0) + 1;
        } else if (ev.event_type === "update") {
            if (ev.from_version && ev.from_version !== "unknown" && ev.from_version !== ev.version) {
                const prev = currentByVersion[ev.from_version] || 0;
                if (prev <= 1) {
                    delete currentByVersion[ev.from_version];
                } else {
                    currentByVersion[ev.from_version] = prev - 1;
                }
            }
            currentByVersion[ev.version] = (currentByVersion[ev.version] || 0) + 1;
        }
    }

    const totalKnownUsers = Object.values(currentByVersion).reduce((sum, n) => sum + (Number(n) || 0), 0);
    const totalFreshInstalls = Object.values(installsByVersion).reduce((sum, n) => sum + (Number(n) || 0), 0);
    return {
        installs: { ...installsByVersion },
        versions: { ...currentByVersion },
        totalKnownUsers,
        totalFreshInstalls,
    };
}

/**
 * Returns the backward-compatible `/stats` payload expected by `check-kaze-stats.bat`.
 */
export async function getLegacyCompatibleStatsFromD1(db) {
    const [legacyRes, eventsRes] = await Promise.all([
        db.prepare("SELECT version, installs, current_count FROM legacy_version_counts").all(),
        db.prepare("SELECT id, event_type, version, from_version FROM ping_events ORDER BY id ASC").all(),
    ]);

    const state = aggregateVersionState(legacyRes?.results ?? [], eventsRes?.results ?? []);
    return {
        total_known_users: state.totalKnownUsers,
        versions: state.versions,
        installs: state.installs,
    };
}

/**
 * Computes the complete analytics dashboard dataset from D1.
 */
export async function computeDashboardAnalytics(db, { days = 30, now = new Date() } = {}) {
    const validDays = days === 7 || days === 90 ? days : 30;
    const today = utcToday(now);
    const weekStart = addUtcDays(today, -6);
    const monthStart = addUtcDays(today, -29);
    const rangeStart = addUtcDays(today, -(validDays - 1));

    const [baselineRow, legacyRes, eventsRes, releasesRes, storeRes] = await Promise.all([
        db.prepare("SELECT imported_date, total_installs, total_versions_sum FROM legacy_kv_baseline WHERE id = 1").first(),
        db.prepare("SELECT version, installs, current_count FROM legacy_version_counts").all(),
        db.prepare(
            `SELECT id, event_id, event_type, version, from_version, event_date, channel, is_legacy
             FROM ping_events ORDER BY id ASC`,
        ).all(),
        db.prepare(
            `SELECT tag_name, published_date, prerelease, installer_downloads, assets_json, fetched_at_unix
             FROM github_release_cache ORDER BY published_date DESC`,
        ).all(),
        db.prepare(
            `SELECT report_date, acquisitions, source, note
             FROM store_acquisitions ORDER BY report_date DESC`,
        ).all(),
    ]);

    const legacyRows = legacyRes?.results ?? [];
    const events = eventsRes?.results ?? [];
    const releaseRows = releasesRes?.results ?? [];
    const storeRows = storeRes?.results ?? [];

    const versionState = aggregateVersionState(legacyRows, events);

    let trackedInstalls = 0;
    let trackedUpdates = 0;
    let legacyEventsCount = 0;
    let deduplicatedEventsCount = 0;
    let unknownOriginUpdates = 0;

    const periods = {
        today: { installs: 0, updates: 0, legacy: 0 },
        week: { installs: 0, updates: 0, legacy: 0 },
        month: { installs: 0, updates: 0, legacy: 0 },
    };

    const channels = {
        github: { installs: 0, updates: 0 },
        microsoft_store: { installs: 0, updates: 0 },
        unknown: { installs: 0, updates: 0 },
    };

    const dailyMap = new Map();
    const migrationMap = new Map();
    const firstSeenByVersion = new Map();
    let baselineInstallsBeforeRange = 0;
    let baselineUpdatesBeforeRange = 0;

    for (const ev of events) {
        const isInstall = ev.event_type === "install";
        const isLegacy = Number(ev.is_legacy) === 1;
        const ch = ALLOWED_CHANNELS.has(ev.channel) ? ev.channel : "unknown";

        if (isInstall) {
            trackedInstalls += 1;
            channels[ch].installs += 1;
        } else {
            trackedUpdates += 1;
            channels[ch].updates += 1;
            if (!ev.from_version || ev.from_version === "unknown") {
                unknownOriginUpdates += 1;
            }
            const fromLabel = ev.from_version || "unknown";
            const key = `${fromLabel}::${ev.version}`;
            migrationMap.set(key, {
                from: fromLabel,
                to: ev.version,
                count: (migrationMap.get(key)?.count || 0) + 1,
            });
        }

        if (isLegacy) legacyEventsCount += 1;
        else deduplicatedEventsCount += 1;

        if (!firstSeenByVersion.has(ev.version) || ev.event_date < firstSeenByVersion.get(ev.version)) {
            firstSeenByVersion.set(ev.version, ev.event_date);
        }

        if (ev.event_date === today) {
            if (isInstall) periods.today.installs += 1;
            else periods.today.updates += 1;
            if (isLegacy) periods.today.legacy += 1;
        }
        if (ev.event_date >= weekStart && ev.event_date <= today) {
            if (isInstall) periods.week.installs += 1;
            else periods.week.updates += 1;
            if (isLegacy) periods.week.legacy += 1;
        }
        if (ev.event_date >= monthStart && ev.event_date <= today) {
            if (isInstall) periods.month.installs += 1;
            else periods.month.updates += 1;
            if (isLegacy) periods.month.legacy += 1;
        }

        if (ev.event_date < rangeStart) {
            if (isInstall) baselineInstallsBeforeRange += 1;
            else baselineUpdatesBeforeRange += 1;
        } else if (ev.event_date <= today) {
            const entry = dailyMap.get(ev.event_date) ?? { installs: 0, updates: 0, legacy: 0 };
            if (isInstall) entry.installs += 1;
            else entry.updates += 1;
            if (isLegacy) entry.legacy += 1;
            dailyMap.set(ev.event_date, entry);
        }
    }

    // Build contiguous UTC date series
    const series = [];
    let cumInstalls = baselineInstallsBeforeRange;
    let cumUpdates = baselineUpdatesBeforeRange;
    for (let i = 0; i < validDays; i += 1) {
        const date = addUtcDays(rangeStart, i);
        const bucket = dailyMap.get(date) ?? { installs: 0, updates: 0, legacy: 0 };
        cumInstalls += bucket.installs;
        cumUpdates += bucket.updates;
        series.push({
            date,
            installs: bucket.installs,
            updates: bucket.updates,
            legacy: bucket.legacy,
            cumulative_installs: cumInstalls,
            cumulative_updates: cumUpdates,
        });
    }

    // Version adoption distribution sorted by semver descending
    const versionDistribution = Object.entries(versionState.versions)
        .map(([version, count]) => ({
            version,
            count: Number(count) || 0,
            installs: Number(versionState.installs[version]) || 0,
            share: versionState.totalKnownUsers > 0
                ? Number((((Number(count) || 0) / versionState.totalKnownUsers) * 100).toFixed(1))
                : 0,
        }))
        .sort((a, b) => compareVersions(b.version, a.version));

    // Update migration table
    const migrations = Array.from(migrationMap.values())
        .map((m) => ({
            ...m,
            share: trackedUpdates > 0 ? Number(((m.count / trackedUpdates) * 100).toFixed(1)) : 0,
        }))
        .sort((a, b) => b.count - a.count || compareVersions(b.to, a.to));

    // Release performance comparison (Day 0 UTC = first 24h bucket, Days 0-6 UTC = first 7 days)
    const releaseMeta = new Map();
    for (const rel of releaseRows) {
        const v = normalizeVersion(rel.tag_name);
        if (!v || rel.prerelease) continue;
        releaseMeta.set(v, {
            version: v,
            tag_name: rel.tag_name,
            release_date: rel.published_date,
            date_source: "github_release",
            installer_downloads: Number(rel.installer_downloads) || 0,
        });
    }

    const allReleaseVersions = new Set([
        ...releaseMeta.keys(),
        ...firstSeenByVersion.keys(),
        ...legacyRows.map((r) => String(r.version)),
    ]);

    const releasePerformance = [];
    for (const version of allReleaseVersions) {
        const meta = releaseMeta.get(version);
        const firstSeen = firstSeenByVersion.get(version) ?? null;
        const releaseDate = meta?.release_date ?? firstSeen;
        const dateSource = meta ? "github_release" : firstSeen ? "first_seen" : "legacy_only";

        let day0Installs = 0;
        let day0Updates = 0;
        let weekInstalls = 0;
        let weekUpdates = 0;
        let totalInstalls = 0;
        let totalUpdates = 0;

        for (const ev of events) {
            if (ev.version !== version) continue;
            const isInstall = ev.event_type === "install";
            if (isInstall) totalInstalls += 1;
            else totalUpdates += 1;

            if (releaseDate) {
                const diff = diffUtcDays(releaseDate, ev.event_date);
                if (diff === 0) {
                    if (isInstall) day0Installs += 1;
                    else day0Updates += 1;
                }
                if (diff >= 0 && diff <= 6) {
                    if (isInstall) weekInstalls += 1;
                    else weekUpdates += 1;
                }
            }
        }

        const legacyRow = legacyRows.find((r) => String(r.version) === version);
        const legacyInstalls = Number(legacyRow?.installs) || 0;

        let windowStatus = "predates_tracking";
        if (releaseDate && (totalInstalls > 0 || totalUpdates > 0 || diffUtcDays(releaseDate, today) <= 30)) {
            const elapsed = diffUtcDays(releaseDate, today);
            if (baselineRow?.imported_date && releaseDate < baselineRow.imported_date) {
                windowStatus = "predates_tracking";
            } else if (elapsed < 6) {
                windowStatus = "in_progress";
            } else {
                windowStatus = "complete";
            }
        }

        releasePerformance.push({
            version,
            release_date: releaseDate,
            date_source: dateSource,
            window_status: windowStatus,
            day0_installs: windowStatus === "predates_tracking" ? null : day0Installs,
            day0_updates: windowStatus === "predates_tracking" ? null : day0Updates,
            first7d_installs: windowStatus === "predates_tracking" ? null : weekInstalls,
            first7d_updates: windowStatus === "predates_tracking" ? null : weekUpdates,
            tracked_installs: totalInstalls,
            tracked_updates: totalUpdates,
            legacy_installs: legacyInstalls,
            github_installer_downloads: meta?.installer_downloads ?? null,
        });
    }
    releasePerformance.sort((a, b) => compareVersions(b.version, a.version));

    // Recent anonymous events (newest first, never exposing event_id verbatim or any PII)
    const recentEvents = events
        .slice(-50)
        .reverse()
        .map((ev) => ({
            event_type: ev.event_type,
            version: ev.version,
            from_version: ev.from_version,
            event_date: ev.event_date,
            channel: ev.channel,
            is_legacy: Number(ev.is_legacy) === 1,
        }));

    // GitHub releases summary (already filtered to installer assets only)
    const githubReleases = releaseRows.map((rel) => {
        let assets = [];
        try {
            assets = JSON.parse(rel.assets_json);
        } catch {
            assets = [];
        }
        return {
            tag_name: rel.tag_name,
            published_date: rel.published_date,
            prerelease: Number(rel.prerelease) === 1,
            installer_downloads: Number(rel.installer_downloads) || 0,
            assets: Array.isArray(assets) ? assets : [],
            fetched_at_unix: Number(rel.fetched_at_unix) || 0,
        };
    });

    const totalGithubInstallerDownloads = githubReleases.reduce(
        (sum, r) => sum + r.installer_downloads,
        0,
    );

    const storeAcquisitionsTotal = storeRows.reduce((sum, r) => sum + (Number(r.acquisitions) || 0), 0);

    return {
        generated_at: now.toISOString(),
        today_utc: today,
        range_days: validDays,
        kpis: {
            total_fresh_installs: versionState.totalFreshInstalls,
            tracked_fresh_installs: trackedInstalls,
            total_recorded_updates: trackedUpdates,
            estimated_install_population: versionState.totalKnownUsers,
            unknown_origin_updates: unknownOriginUpdates,
            legacy_events_count: legacyEventsCount,
            deduplicated_events_count: deduplicatedEventsCount,
            periods,
        },
        baseline: baselineRow
            ? {
                present: true,
                imported_date: baselineRow.imported_date,
                total_installs: Number(baselineRow.total_installs) || 0,
                total_versions_sum: Number(baselineRow.total_versions_sum) || 0,
            }
            : { present: false, imported_date: null, total_installs: 0, total_versions_sum: 0 },
        channels,
        series,
        version_distribution: versionDistribution,
        migrations,
        release_performance: releasePerformance,
        recent_events: recentEvents,
        github_releases: {
            repo: GITHUB_REPO,
            total_installer_downloads: totalGithubInstallerDownloads,
            releases: githubReleases,
            last_fetched_unix: githubReleases.reduce((max, r) => Math.max(max, r.fetched_at_unix), 0) || null,
        },
        store_acquisitions: {
            available: storeRows.length > 0,
            total_acquisitions: storeRows.length > 0 ? storeAcquisitionsTotal : null,
            rows: storeRows.map((r) => ({
                report_date: r.report_date,
                acquisitions: Number(r.acquisitions) || 0,
                source: r.source,
                note: r.note || null,
            })),
        },
    };
}

/**
 * Fetches GitHub Releases for `andrews257/Kaze`, filters out checksums and source archives,
 * and caches the results in D1 for 30 minutes.
 */
export async function getGitHubReleasesCached(db, { env = {}, forceRefresh = false, fetchFn = fetch, nowUnix = Math.floor(Date.now() / 1000) } = {}) {
    if (!forceRefresh) {
        const cached = await db
            .prepare(
                `SELECT tag_name, published_date, prerelease, installer_downloads, assets_json, fetched_at_unix
                 FROM github_release_cache ORDER BY published_date DESC`,
            )
            .all();
        const rows = cached?.results ?? [];
        if (rows.length > 0) {
            const newestFetch = rows.reduce((max, r) => Math.max(max, Number(r.fetched_at_unix) || 0), 0);
            if (nowUnix - newestFetch < GITHUB_CACHE_TTL_SECS) {
                return {
                    source: "cache",
                    repo: GITHUB_REPO,
                    fetched_at_unix: newestFetch,
                    total_installer_downloads: rows.reduce((sum, r) => sum + (Number(r.installer_downloads) || 0), 0),
                    releases: rows.map((r) => ({
                        tag_name: r.tag_name,
                        published_date: r.published_date,
                        prerelease: Number(r.prerelease) === 1,
                        installer_downloads: Number(r.installer_downloads) || 0,
                        assets: safeJsonParse(r.assets_json, []),
                    })),
                };
            }
        }
    }

    const headers = {
        Accept: "application/vnd.github+json",
        "User-Agent": "Kaze-Analytics-Worker",
    };
    if (env.GITHUB_TOKEN) {
        headers.Authorization = `Bearer ${env.GITHUB_TOKEN}`;
    }

    const response = await fetchFn(`https://api.github.com/repos/${GITHUB_REPO}/releases?per_page=100`, {
        headers,
    });
    if (!response.ok) {
        // Fall back to stale cache if available rather than failing the dashboard.
        const stale = await db
            .prepare(
                `SELECT tag_name, published_date, prerelease, installer_downloads, assets_json, fetched_at_unix
                 FROM github_release_cache ORDER BY published_date DESC`,
            )
            .all();
        const rows = stale?.results ?? [];
        if (rows.length > 0) {
            return {
                source: "stale_cache",
                repo: GITHUB_REPO,
                warning: `GitHub API returned HTTP ${response.status}`,
                fetched_at_unix: rows.reduce((max, r) => Math.max(max, Number(r.fetched_at_unix) || 0), 0),
                total_installer_downloads: rows.reduce((sum, r) => sum + (Number(r.installer_downloads) || 0), 0),
                releases: rows.map((r) => ({
                    tag_name: r.tag_name,
                    published_date: r.published_date,
                    prerelease: Number(r.prerelease) === 1,
                    installer_downloads: Number(r.installer_downloads) || 0,
                    assets: safeJsonParse(r.assets_json, []),
                })),
            };
        }
        throw new Error(`GitHub API returned HTTP ${response.status}`);
    }

    const rawReleases = await response.json();
    if (!Array.isArray(rawReleases)) {
        throw new Error("Unexpected GitHub releases payload.");
    }

    const filtered = rawReleases
        .filter((r) => r && !r.draft && typeof r.tag_name === "string")
        .map((r) => {
            const assets = (Array.isArray(r.assets) ? r.assets : [])
                .filter((a) => a && isInstallerAsset(a.name))
                .map((a) => ({
                    name: a.name,
                    download_count: Math.max(0, Number(a.download_count) || 0),
                    size: Math.max(0, Number(a.size) || 0),
                }));
            const installerDownloads = assets.reduce((sum, a) => sum + a.download_count, 0);
            const publishedDate = typeof r.published_at === "string" && r.published_at.length >= 10
                ? r.published_at.slice(0, 10)
                : utcToday();
            return {
                tag_name: r.tag_name,
                published_date: publishedDate,
                prerelease: Boolean(r.prerelease),
                installer_downloads: installerDownloads,
                assets,
            };
        });

    if (filtered.length > 0) {
        const statements = filtered.map((r) =>
            db.prepare(
                `INSERT INTO github_release_cache
                 (tag_name, published_date, prerelease, installer_downloads, assets_json, fetched_at_unix)
                 VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT(tag_name) DO UPDATE SET
                   published_date = excluded.published_date,
                   prerelease = excluded.prerelease,
                   installer_downloads = excluded.installer_downloads,
                   assets_json = excluded.assets_json,
                   fetched_at_unix = excluded.fetched_at_unix`,
            ).bind(
                r.tag_name,
                r.published_date,
                r.prerelease ? 1 : 0,
                r.installer_downloads,
                JSON.stringify(r.assets),
                nowUnix,
            ),
        );
        await db.batch(statements);
    }

    return {
        source: "github_api",
        repo: GITHUB_REPO,
        fetched_at_unix: nowUnix,
        total_installer_downloads: filtered.reduce((sum, r) => sum + r.installer_downloads, 0),
        releases: filtered,
    };
}

/**
 * Validates and imports Microsoft Store acquisition rows (manual import or authorized integration).
 */
export async function importStoreAcquisitions(db, rows) {
    if (!Array.isArray(rows) || rows.length === 0) {
        return { ok: false, error: "Provide a non-empty array of { date, acquisitions } rows." };
    }
    if (rows.length > 1000) {
        return { ok: false, error: "Maximum 1000 rows per import." };
    }

    const statements = [];
    let imported = 0;
    for (const row of rows) {
        const date = typeof row?.date === "string" ? row.date.trim() : "";
        const acq = Number(row?.acquisitions);
        const source = typeof row?.source === "string" && row.source.trim()
            ? row.source.trim().slice(0, 48)
            : "manual_import";
        const note = typeof row?.note === "string" && row.note.trim()
            ? row.note.trim().slice(0, 120)
            : null;
        if (!DATE_PATTERN.test(date) || !Number.isFinite(acq) || acq < 0 || !Number.isInteger(acq)) {
            return { ok: false, error: `Invalid row: date='${date}', acquisitions='${row?.acquisitions}'.` };
        }
        statements.push(
            db.prepare(
                `INSERT INTO store_acquisitions (report_date, acquisitions, source, note)
                 VALUES (?, ?, ?, ?)
                 ON CONFLICT(report_date) DO UPDATE SET
                   acquisitions = excluded.acquisitions,
                   source = excluded.source,
                   note = excluded.note`,
            ).bind(date, acq, source, note),
        );
        imported += 1;
    }

    await db.batch(statements);
    return { ok: true, imported };
}

function safeJsonParse(raw, fallback) {
    try {
        return JSON.parse(raw);
    } catch {
        return fallback;
    }
}
