# Kaze Private Analytics Setup & Deployment Guide

This guide covers setting up Cloudflare D1, protecting the private developer dashboard, migrating the existing Workers KV baseline, and reviewing privacy disclosures before deploying to production.

> **Do not commit secrets or database IDs containing credentials.** Keep `STATS_SECRET`, `ADMIN_REPLY_SECRET`, `DISCORD_WEBHOOK_URL`, and optional `GITHUB_TOKEN` in Cloudflare Worker Secrets only.

## 1. Create and migrate Cloudflare D1

From `feedback-worker/`:

```powershell
# 1. Create the free-tier D1 database
npx.cmd wrangler@4 d1 create kaze-analytics
```

Copy the returned `database_id` into `feedback-worker/wrangler.toml` by uncommenting the `[[d1_databases]]` block:

```toml
[[d1_databases]]
binding = "DB"
database_name = "kaze-analytics"
database_id = "<YOUR_DATABASE_ID>"
migrations_dir = "migrations"
```

Apply the schema migration:

```powershell
# Local dry-run first
npx.cmd wrangler@4 d1 migrations apply kaze-analytics --local

# Production (only after you have reviewed everything)
npx.cmd wrangler@4 d1 migrations apply kaze-analytics --remote
```

## 2. Deploy the Worker

```powershell
Set-Location feedback-worker
npx.cmd wrangler@4 deploy
```

Existing endpoints continue working unchanged:
- `POST /report` (public, rate-limited)
- `POST /replies` (public, rate-limited)
- `POST /admin/reply` (requires `ADMIN_REPLY_SECRET`)
- `POST /ping` (public, rate-limited; accepts both v2 deduplicated events and legacy v1 payloads)
- `GET /stats` (backward-compatible JSON for `check-kaze-stats.bat`)

## 3. Protect the dashboard & admin endpoints

### Option A: Cloudflare Access (Recommended for production)

1. In **Cloudflare Zero Trust → Access → Applications**, create a **Self-hosted** application protecting:
   - `kaze-feedback.<your-subdomain>.workers.dev/dashboard*`
   - `kaze-feedback.<your-subdomain>.workers.dev/api/*`
   - (Optionally keep `/stats` accessible with `Authorization: Bearer <STATS_SECRET>` via a Service Token or Bypass rule only if you continue using `check-kaze-stats.bat`, since the Worker still enforces `STATS_SECRET` server-side.)
2. Add an **Allow** policy restricted to your email address.
3. Copy your **Team Domain** (e.g. `your-team.cloudflareaccess.com`) and the application's **AUD tag**.
4. Set them as Worker environment variables/secrets:
   ```powershell
   npx.cmd wrangler@4 secret put CF_ACCESS_TEAM_DOMAIN
   npx.cmd wrangler@4 secret put CF_ACCESS_AUD
   ```
The Worker cryptographically verifies the `Cf-Access-Jwt-Assertion` RS256 JWT against your team's JWKS before serving `/dashboard` or `/api/*`.

### Option B: `STATS_SECRET` browser session fallback

If Cloudflare Access is not yet configured, visiting `/dashboard` serves a minimal sign-in page. Entering `STATS_SECRET` POSTs to `/api/auth/login`, which verifies the secret using constant-time comparison and sets an `HttpOnly; SameSite=Strict; Secure` HMAC-signed cookie valid for 12 hours. `STATS_SECRET` is never embedded in HTML/JavaScript or stored in `localStorage`.

### Optional: Higher GitHub API rate limit

Unauthenticated GitHub API requests are limited to 60/hour per IP. Responses are cached in D1 for 30 minutes. To avoid rate limits, you can optionally add a read-only public-repo token:

```powershell
npx.cmd wrangler@4 secret put GITHUB_TOKEN
```

## 4. Migrate the existing KV baseline (one-time, idempotent)

After deploying with D1 bound, run the idempotent migration to snapshot `stats:versions` from `FEEDBACK_REPLIES` KV into D1's `legacy_kv_baseline` and `legacy_version_counts` tables:

```powershell
$worker = "https://kaze-feedback.<YOUR-SUBDOMAIN>.workers.dev"
$secret = Read-Host "STATS_SECRET" -AsSecureString
$bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secret)
try { $plain = [Runtime.InteropServices.Marshal]::PtrToStringAuto($bstr) }
finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }

Invoke-RestMethod -Method Post -Uri "$worker/api/admin/migrate-kv" `
  -Headers @{ Authorization = "Bearer $plain" } `
  -ContentType "application/json" -Body "{}"
```

Guarantees:
- **Never deletes** `stats:versions` from KV.
- **Never double-counts** if run multiple times (single-row PK `id = 1` + `INSERT OR IGNORE`).
- **Never invents** historical dates or update counts before the import date.

## 5. Microsoft Store acquisitions (manual import)

Partner Center acquisition data is not fetched automatically without an authorized Partner Center API integration. From the dashboard's **Microsoft Store acquisitions → Import** drawer, you can paste:

- **CSV lines**: `YYYY-MM-DD,count`
- **JSON array**: `[{"date":"2026-12-28","acquisitions":14,"source":"partner_center"}]`

Store acquisitions are displayed in their own panel and are never mixed into Worker `/ping` counts or GitHub installer download totals.

## 6. Local verification

```powershell
# Run automated backend & calculation tests (uses real SQLite via node:sqlite)
node --test feedback-worker/tests/analytics.test.mjs
```

## 7. Privacy, platform & signing review checklist (before releasing Kaze client changes)

Review these points before shipping a Kaze build with the updated v2 `/ping` payload:

1. **Microsoft Store listing & Privacy Policy**: Update the Partner Center privacy policy URL/text to reflect that Kaze sends a one-time anonymous install/update ping containing event type, version(s), compile-time distribution channel (`microsoft_store` / `github`), and a temporary random per-event deduplication ID cleared on acknowledgment, with only the UTC date bucket stored server-side.
2. **Data minimization & consent**: No persistent device ID, username, IP address in application storage, fingerprint, location, or ongoing heartbeat/session tracking is added. Because this only extends the existing one-time anonymous version counter with a cleared retry token, channel, and UTC date bucket, review whether your Store/SignPath privacy disclosures consider it opt-out or require a first-run notice.
3. **Code-signing transparency (SignPath / open-source)**: Verify the updated `README.md` Privacy section accurately matches `src/sys/feedback.rs` and `feedback-worker/worker.mjs`. Note that non-`store` builds default `DISTRIBUTION_CHANNEL` to `"github"`; custom third-party forks compiled without `--features store` will report `"github"` unless built with a different `KAZE_FEEDBACK_URL` or disabled.
4. **Backward compatibility**: Older Kaze clients sending `{ event, version }` or `{ event, from, to }` continue to be accepted and are marked `is_legacy = 1` in D1 so deduplicated and legacy counts remain clearly separated.
