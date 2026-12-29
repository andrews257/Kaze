-- Kaze Anonymous Analytics Schema (Cloudflare D1 / SQLite)
-- Privacy: stores NO IP addresses, usernames, persistent device IDs,
-- fingerprints, sub-day timestamps, or ongoing usage activity.

-- Detailed anonymous install/update events recorded after D1 tracking began.
CREATE TABLE IF NOT EXISTS ping_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Random per-event UUID/hex token for idempotent retry deduplication.
    -- NULL only for legacy v1 clients that do not send event_id.
    event_id TEXT UNIQUE,
    event_type TEXT NOT NULL CHECK (event_type IN ('install', 'update')),
    version TEXT NOT NULL,
    from_version TEXT,
    -- UTC date bucket only (YYYY-MM-DD). No hours/minutes/seconds stored.
    event_date TEXT NOT NULL,
    -- Compile-time distribution channel when reliably known.
    channel TEXT NOT NULL DEFAULT 'unknown' CHECK (channel IN ('github', 'microsoft_store', 'unknown')),
    -- 1 for legacy v1 payloads where deduplication cannot be guaranteed.
    is_legacy INTEGER NOT NULL DEFAULT 0 CHECK (is_legacy IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_ping_events_date ON ping_events (event_date);
CREATE INDEX IF NOT EXISTS idx_ping_events_type_date ON ping_events (event_type, event_date);
CREATE INDEX IF NOT EXISTS idx_ping_events_version ON ping_events (version);
CREATE INDEX IF NOT EXISTS idx_ping_events_migration ON ping_events (event_type, from_version, version);

-- Single-row metadata for the one-time, idempotent import of legacy Workers KV stats:versions.
-- Preserves the historical baseline without inventing historical dates or update counts.
CREATE TABLE IF NOT EXISTS legacy_kv_baseline (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    imported_date TEXT NOT NULL,
    total_installs INTEGER NOT NULL DEFAULT 0,
    total_versions_sum INTEGER NOT NULL DEFAULT 0,
    raw_snapshot_json TEXT NOT NULL
);

-- Historical aggregate counts per version imported from KV stats:versions.
CREATE TABLE IF NOT EXISTS legacy_version_counts (
    version TEXT PRIMARY KEY,
    installs INTEGER NOT NULL DEFAULT 0,
    current_count INTEGER NOT NULL DEFAULT 0
);

-- Cached GitHub Releases download counts (installer assets only; no checksums/source archives).
CREATE TABLE IF NOT EXISTS github_release_cache (
    tag_name TEXT PRIMARY KEY,
    published_date TEXT NOT NULL,
    prerelease INTEGER NOT NULL DEFAULT 0,
    installer_downloads INTEGER NOT NULL DEFAULT 0,
    assets_json TEXT NOT NULL,
    fetched_at_unix INTEGER NOT NULL
);

-- Optional manually imported (or authorized API) Microsoft Store acquisition counts.
-- Kept strictly separate from Worker /ping events and GitHub release downloads.
CREATE TABLE IF NOT EXISTS store_acquisitions (
    report_date TEXT PRIMARY KEY,
    acquisitions INTEGER NOT NULL CHECK (acquisitions >= 0),
    source TEXT NOT NULL DEFAULT 'manual_import',
    note TEXT
);
