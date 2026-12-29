export const DASHBOARD_CSP = [
    "default-src 'self'",
    "script-src 'unsafe-inline'",
    "style-src 'unsafe-inline'",
    "img-src 'self' data:",
    "connect-src 'self'",
    "frame-ancestors 'none'",
    "base-uri 'none'",
    "form-action 'self'",
].join("; ");

const KAZE_MARK_SVG = `<svg width="22" height="22" viewBox="0 0 24 24" fill="none" aria-hidden="true">
  <rect x="2" y="7" width="20" height="10" rx="5" fill="#18181d" stroke="rgba(255,255,255,0.22)" stroke-width="1.25"/>
  <circle cx="8" cy="12" r="2.2" fill="#5ce0a8"/>
  <rect x="12.5" y="10.8" width="6.2" height="2.4" rx="1.2" fill="rgba(255,255,255,0.52)"/>
</svg>`;

const SHARED_CSS = `
:root {
  color-scheme: dark;
  --bg: #09090b;
  --bg-elevated: #111115;
  --bg-surface: #15151a;
  --bg-well: #0c0c10;
  --bg-hover: rgba(255, 255, 255, 0.045);
  --rim: rgba(255, 255, 255, 0.075);
  --rim-strong: rgba(255, 255, 255, 0.13);
  --text: #ececf1;
  --text-secondary: #a1a1aa;
  --text-muted: #71717a;
  --mint: #5ce0a8;
  --mint-soft: rgba(92, 224, 168, 0.12);
  --blue: #7aa2f7;
  --blue-soft: rgba(122, 162, 247, 0.12);
  --amber: #e0af68;
  --amber-soft: rgba(224, 175, 104, 0.12);
  --danger: #f7768e;
  --danger-soft: rgba(247, 118, 142, 0.12);
  --radius: 14px;
  --radius-sm: 10px;
  --radius-pill: 999px;
  --font: "Segoe UI Variable Text", "Segoe UI", -apple-system, BlinkMacSystemFont, "Inter", system-ui, sans-serif;
}

* { box-sizing: border-box; }
html, body {
  margin: 0;
  padding: 0;
  background: var(--bg);
  color: var(--text);
  font-family: var(--font);
  font-size: 14px;
  line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}

.num {
  font-variant-numeric: tabular-nums lining-nums;
}

button, input, textarea {
  font: inherit;
  color: inherit;
}

button {
  cursor: pointer;
}

.page {
  max-width: 1240px;
  margin: 0 auto;
  padding: 20px 24px 48px;
}

/* Header */
.topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding-bottom: 18px;
  border-bottom: 1px solid var(--rim);
  flex-wrap: wrap;
}

.brand {
  display: flex;
  align-items: center;
  gap: 11px;
}

.brand-title {
  font-size: 16px;
  font-weight: 600;
  letter-spacing: -0.015em;
}

.brand-sub {
  font-size: 12px;
  color: var(--text-muted);
}

.controls {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.freshness {
  font-size: 12px;
  color: var(--text-muted);
  margin-right: 4px;
}

.seg {
  display: inline-flex;
  align-items: center;
  background: var(--bg-well);
  border: 1px solid var(--rim);
  border-radius: var(--radius-pill);
  padding: 3px;
  gap: 2px;
}

.seg button {
  background: transparent;
  border: 0;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  padding: 5px 11px;
  border-radius: var(--radius-pill);
  transition: background-color 140ms ease, color 140ms ease;
}

.seg button:hover {
  color: var(--text);
}

.seg button.active {
  background: var(--bg-surface);
  color: var(--text);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.08), 0 1px 2px rgba(0,0,0,0.35);
}

.btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  background: var(--bg-surface);
  border: 1px solid var(--rim-strong);
  border-radius: var(--radius-pill);
  padding: 6px 13px;
  font-size: 12px;
  font-weight: 500;
  color: var(--text);
  transition: background-color 140ms ease, border-color 140ms ease, opacity 140ms ease;
}

.btn:hover { background: #1c1c22; }
.btn:disabled { opacity: 0.55; cursor: default; }
.btn-ghost {
  background: transparent;
  border-color: var(--rim);
  color: var(--text-secondary);
}
.btn-ghost:hover {
  background: var(--bg-hover);
  color: var(--text);
}
.btn-mint {
  background: var(--mint-soft);
  border-color: rgba(92, 224, 168, 0.28);
  color: var(--mint);
}
.btn-mint:hover {
  background: rgba(92, 224, 168, 0.18);
}

/* Status banner */
.banner {
  margin-top: 16px;
  padding: 10px 14px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--rim);
  background: var(--bg-elevated);
  font-size: 12.5px;
  color: var(--text-secondary);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.banner.warn {
  border-color: rgba(224, 175, 104, 0.24);
  background: rgba(224, 175, 104, 0.06);
  color: #e6c690;
}
.banner.error {
  border-color: rgba(247, 118, 142, 0.28);
  background: var(--danger-soft);
  color: #f9a0b0;
}

/* Sections & Surfaces */
.section {
  margin-top: 22px;
}

.kpi-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
}

.kpi {
  background: var(--bg-elevated);
  border: 1px solid var(--rim);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.035);
  border-radius: var(--radius);
  padding: 16px 18px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.kpi-label {
  font-size: 12px;
  color: var(--text-secondary);
  font-weight: 500;
  display: flex;
  align-items: center;
  gap: 6px;
}

.dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  display: inline-block;
  flex-shrink: 0;
}
.dot.mint { background: var(--mint); }
.dot.blue { background: var(--blue); }
.dot.amber { background: var(--amber); }
.dot.muted { background: var(--text-muted); }

.kpi-value {
  font-size: 30px;
  font-weight: 600;
  letter-spacing: -0.025em;
  line-height: 1.15;
  margin-top: 2px;
}

.kpi-note {
  font-size: 11.5px;
  color: var(--text-muted);
}

/* Period strip */
.period-strip {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 12px;
  margin-top: 12px;
}

.period {
  background: var(--bg-well);
  border: 1px solid var(--rim);
  border-radius: var(--radius-sm);
  padding: 12px 16px;
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.period-title {
  font-size: 12px;
  color: var(--text-secondary);
  font-weight: 500;
}

.period-metrics {
  display: flex;
  align-items: baseline;
  gap: 14px;
  font-size: 13px;
}

.period-metrics strong {
  font-size: 16px;
  font-weight: 600;
}

/* Panel */
.panel {
  background: var(--bg-elevated);
  border: 1px solid var(--rim);
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.035);
  border-radius: var(--radius);
  padding: 18px 20px;
}

.panel-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 14px;
  flex-wrap: wrap;
}

.panel-title {
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.01em;
}

.panel-sub {
  font-size: 12px;
  color: var(--text-muted);
  margin-top: 2px;
}

.two-col {
  display: grid;
  grid-template-columns: minmax(0, 1.15fr) minmax(0, 0.85fr);
  gap: 14px;
}

.equal-col {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px;
}

/* Chart */
.chart-wrap {
  position: relative;
  width: 100%;
  height: 256px;
}

.chart-wrap svg {
  width: 100%;
  height: 100%;
  display: block;
  overflow: visible;
}

.chart-legend {
  display: flex;
  align-items: center;
  gap: 16px;
  font-size: 12px;
  color: var(--text-secondary);
  margin-top: 8px;
}

.chart-legend span {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.tooltip {
  position: absolute;
  pointer-events: none;
  background: rgba(18, 18, 22, 0.96);
  border: 1px solid var(--rim-strong);
  border-radius: 10px;
  padding: 8px 11px;
  font-size: 12px;
  min-width: 150px;
  box-shadow: 0 10px 26px rgba(0, 0, 0, 0.5);
  z-index: 10;
  opacity: 0;
  transition: opacity 90ms ease;
}

.tooltip-date {
  font-weight: 600;
  color: var(--text);
  margin-bottom: 4px;
}

.tooltip-row {
  display: flex;
  justify-content: space-between;
  gap: 14px;
  color: var(--text-secondary);
}

/* Bars */
.bar-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.bar-row {
  display: grid;
  grid-template-columns: 76px minmax(0, 1fr) 92px;
  align-items: center;
  gap: 12px;
  font-size: 12.5px;
}

.bar-ver {
  font-weight: 600;
  color: var(--text);
}

.bar-track {
  height: 8px;
  background: var(--bg-well);
  border-radius: 999px;
  overflow: hidden;
  border: 1px solid rgba(255,255,255,0.04);
}

.bar-fill {
  height: 100%;
  background: var(--mint);
  border-radius: 999px;
  transition: width 260ms ease;
}

.bar-fill.older {
  background: rgba(122, 162, 247, 0.72);
}

.bar-meta {
  text-align: right;
  color: var(--text-secondary);
  font-size: 12px;
}

/* Tables */
.table-wrap {
  overflow-x: auto;
}

table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12.5px;
}

th {
  text-align: left;
  font-weight: 500;
  color: var(--text-muted);
  font-size: 11.5px;
  padding: 0 10px 10px;
  border-bottom: 1px solid var(--rim);
  white-space: nowrap;
}

th.right, td.right { text-align: right; }

td {
  padding: 10px;
  border-bottom: 1px solid rgba(255,255,255,0.04);
  color: var(--text-secondary);
  white-space: nowrap;
}

tr:last-child td { border-bottom: 0; }
tbody tr:hover td { background: rgba(255,255,255,0.02); }
td strong { color: var(--text); font-weight: 500; }

/* Badges */
.badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: var(--radius-pill);
  font-size: 11px;
  font-weight: 500;
  border: 1px solid transparent;
}

.badge.mint {
  color: var(--mint);
  background: var(--mint-soft);
  border-color: rgba(92, 224, 168, 0.22);
}
.badge.blue {
  color: var(--blue);
  background: var(--blue-soft);
  border-color: rgba(122, 162, 247, 0.22);
}
.badge.amber {
  color: var(--amber);
  background: var(--amber-soft);
  border-color: rgba(224, 175, 104, 0.22);
}
.badge.neutral {
  color: var(--text-secondary);
  background: rgba(255, 255, 255, 0.05);
  border-color: var(--rim);
}

/* Empty states */
.empty {
  padding: 24px 16px;
  text-align: center;
  color: var(--text-muted);
  font-size: 12.5px;
  border: 1px dashed rgba(255,255,255,0.09);
  border-radius: var(--radius-sm);
  background: var(--bg-well);
}
.empty strong {
  display: block;
  color: var(--text-secondary);
  margin-bottom: 4px;
  font-weight: 500;
}

/* Store import drawer */
.import-box {
  margin-top: 12px;
  padding: 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-well);
  border: 1px solid var(--rim);
}
.import-box textarea {
  width: 100%;
  min-height: 76px;
  background: #08080b;
  border: 1px solid var(--rim-strong);
  border-radius: 8px;
  padding: 8px 10px;
  font-family: ui-monospace, SFMono-Regular, Consolas, monospace;
  font-size: 12px;
  resize: vertical;
  margin-top: 8px;
}
.import-actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 8px;
  font-size: 12px;
  color: var(--text-muted);
}

/* Footer */
footer {
  margin-top: 28px;
  padding-top: 16px;
  border-top: 1px solid var(--rim);
  display: flex;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
  font-size: 11.5px;
  color: var(--text-muted);
}

/* Login screen */
.login-shell {
  min-height: 100vh;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
}
.login-card {
  width: 100%;
  max-width: 390px;
  background: var(--bg-elevated);
  border: 1px solid var(--rim-strong);
  border-radius: 18px;
  padding: 28px 26px 24px;
  box-shadow: inset 0 1px 0 rgba(255,255,255,0.05), 0 24px 60px rgba(0,0,0,0.45);
}
.login-card h1 {
  font-size: 18px;
  font-weight: 600;
  margin: 14px 0 4px;
  letter-spacing: -0.015em;
}
.login-card p {
  margin: 0 0 18px;
  font-size: 12.5px;
  color: var(--text-secondary);
}
.login-input {
  width: 100%;
  background: var(--bg-well);
  border: 1px solid var(--rim-strong);
  border-radius: 10px;
  padding: 10px 12px;
  font-size: 13px;
  outline: none;
}
.login-input:focus {
  border-color: rgba(92, 224, 168, 0.55);
}
.login-submit {
  width: 100%;
  justify-content: center;
  margin-top: 12px;
  padding: 10px 14px;
  font-size: 13px;
}
.login-err {
  margin-top: 10px;
  font-size: 12px;
  color: #f9a0b0;
  min-height: 18px;
}

@media (max-width: 1020px) {
  .kpi-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .two-col, .equal-col { grid-template-columns: 1fr; }
}
@media (max-width: 640px) {
  .page { padding: 16px 14px 36px; }
  .kpi-grid, .period-strip { grid-template-columns: 1fr; }
  .bar-row { grid-template-columns: 64px minmax(0, 1fr) 84px; }
}
`;

export function renderLoginHtml() {
    return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Kaze Analytics — Sign in</title>
  <style>${SHARED_CSS}</style>
</head>
<body>
  <main class="login-shell">
    <form class="login-card" id="login-form" autocomplete="off">
      ${KAZE_MARK_SVG}
      <h1>Kaze Analytics</h1>
      <p>Private developer dashboard. Enter your <code>STATS_SECRET</code> to start a secure HttpOnly session, or configure Cloudflare Access in front of this route.</p>
      <label for="secret-input" style="display:block;font-size:11.5px;color:var(--text-secondary);margin-bottom:6px;">STATS_SECRET</label>
      <input class="login-input" id="secret-input" type="password" name="secret" required autofocus placeholder="Enter secret">
      <button class="btn btn-mint login-submit" id="login-btn" type="submit">Unlock Dashboard</button>
      <div class="login-err" id="login-err" role="alert"></div>
    </form>
  </main>
  <script>
    const form = document.getElementById("login-form");
    const input = document.getElementById("secret-input");
    const err = document.getElementById("login-err");
    const btn = document.getElementById("login-btn");
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      err.textContent = "";
      btn.disabled = true;
      try {
        const res = await fetch("/api/auth/login", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ secret: input.value }),
        });
        if (!res.ok) {
          err.textContent = res.status === 401 ? "Invalid secret." : "Unable to sign in (" + res.status + ").";
          btn.disabled = false;
          input.select();
          return;
        }
        window.location.href = "/dashboard";
      } catch {
        err.textContent = "Network error. Please try again.";
        btn.disabled = false;
      }
    });
  </script>
</body>
</html>`;
}

export function renderDashboardHtml({ authMethod = "unknown" } = {}) {
    const showLogout = authMethod === "session_cookie";
    return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Kaze Analytics</title>
  <style>${SHARED_CSS}</style>
</head>
<body>
  <div class="page">
    <header class="topbar">
      <div class="brand">
        ${KAZE_MARK_SVG}
        <div>
          <div class="brand-title">Kaze Analytics</div>
          <div class="brand-sub">Privacy-preserving install &amp; adoption telemetry</div>
        </div>
      </div>
      <div class="controls">
        <span class="freshness num" id="last-refreshed">Loading…</span>
        <div class="seg" role="group" aria-label="Date range">
          <button type="button" data-days="7">7d</button>
          <button type="button" data-days="30" class="active">30d</button>
          <button type="button" data-days="90">90d</button>
        </div>
        <button type="button" class="btn" id="refresh-btn">Refresh</button>
        ${showLogout ? `<button type="button" class="btn btn-ghost" id="logout-btn">Sign out</button>` : ""}
      </div>
    </header>

    <div id="banner-area"></div>

    <!-- KPI strip -->
    <section class="section">
      <div class="kpi-grid">
        <article class="kpi">
          <div class="kpi-label"><span class="dot mint"></span>Fresh installs</div>
          <div class="kpi-value num" id="kpi-installs">—</div>
          <div class="kpi-note num" id="kpi-installs-note">Total reported across baseline &amp; D1</div>
        </article>
        <article class="kpi">
          <div class="kpi-label"><span class="dot blue"></span>Recorded updates</div>
          <div class="kpi-value num" id="kpi-updates">—</div>
          <div class="kpi-note num" id="kpi-updates-note">Since detailed tracking began</div>
        </article>
        <article class="kpi">
          <div class="kpi-label"><span class="dot amber"></span>Est. install population</div>
          <div class="kpi-value num" id="kpi-population">—</div>
          <div class="kpi-note" id="kpi-population-note">Estimate only — not unique or active users</div>
        </article>
        <article class="kpi">
          <div class="kpi-label"><span class="dot muted"></span>Channels (tracked events)</div>
          <div class="kpi-value num" id="kpi-channels">—</div>
          <div class="kpi-note num" id="kpi-channels-note">GitHub · Store · Unknown</div>
        </article>
      </div>

      <div class="period-strip">
        <div class="period">
          <span class="period-title">Today (UTC)</span>
          <span class="period-metrics num">
            <span><strong id="p-today-i">—</strong> <span style="color:var(--mint)">installs</span></span>
            <span><strong id="p-today-u">—</strong> <span style="color:var(--blue)">updates</span></span>
          </span>
        </div>
        <div class="period">
          <span class="period-title">Last 7 days</span>
          <span class="period-metrics num">
            <span><strong id="p-week-i">—</strong> <span style="color:var(--mint)">installs</span></span>
            <span><strong id="p-week-u">—</strong> <span style="color:var(--blue)">updates</span></span>
          </span>
        </div>
        <div class="period">
          <span class="period-title">Last 30 days</span>
          <span class="period-metrics num">
            <span><strong id="p-month-i">—</strong> <span style="color:var(--mint)">installs</span></span>
            <span><strong id="p-month-u">—</strong> <span style="color:var(--blue)">updates</span></span>
          </span>
        </div>
      </div>
    </section>

    <!-- Growth chart -->
    <section class="section">
      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">Growth over time</div>
            <div class="panel-sub" id="chart-subtitle">UTC date buckets recorded after D1 tracking began (legacy baseline excluded from timeline)</div>
          </div>
          <div class="seg" role="group" aria-label="Chart mode">
            <button type="button" data-mode="daily" class="active">Daily</button>
            <button type="button" data-mode="cumulative">Cumulative</button>
          </div>
        </div>
        <div class="chart-wrap" id="chart-wrap">
          <div class="tooltip" id="chart-tooltip"></div>
        </div>
        <div class="chart-legend">
          <span><span class="dot mint"></span>Fresh installs</span>
          <span><span class="dot blue"></span>Updates</span>
          <span id="legend-legacy" style="margin-left:auto;color:var(--text-muted)"></span>
        </div>
      </div>
    </section>

    <!-- Adoption & Migrations -->
    <section class="section two-col">
      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">Version adoption</div>
            <div class="panel-sub">Distribution of last-reported versions (baseline + D1 events)</div>
          </div>
        </div>
        <div id="version-bars" class="bar-list"></div>
      </div>
      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">Update migrations</div>
            <div class="panel-sub">Recorded transitions since detailed tracking began</div>
          </div>
        </div>
        <div id="migrations-wrap" class="table-wrap"></div>
      </div>
    </section>

    <!-- Release performance -->
    <section class="section">
      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">Release performance</div>
            <div class="panel-sub">First 24h (Day 0 UTC bucket) and first 7 days (Days 0–6 UTC) from release date where tracked</div>
          </div>
        </div>
        <div id="release-perf-wrap" class="table-wrap"></div>
      </div>
    </section>

    <!-- Separate Distribution Channels -->
    <section class="section equal-col">
      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">GitHub installer downloads</div>
            <div class="panel-sub" id="gh-sub">Excludes checksum files (.sha256/.sig) and source archives · separate from Worker pings</div>
          </div>
          <button type="button" class="btn btn-ghost" id="gh-refresh-btn">Sync GitHub</button>
        </div>
        <div id="gh-wrap" class="table-wrap"></div>
      </div>

      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">Microsoft Store acquisitions</div>
            <div class="panel-sub">Partner Center metric · separate from GitHub downloads and Worker pings</div>
          </div>
          <button type="button" class="btn btn-ghost" id="store-toggle-btn">Import</button>
        </div>
        <div id="store-wrap"></div>
        <div id="store-import-box" class="import-box" hidden>
          <div style="font-size:12px;color:var(--text-secondary);">Paste CSV lines (<code>YYYY-MM-DD,count</code>) or JSON array (<code>[{"date":"2026-12-01","acquisitions":12}]</code>):</div>
          <textarea id="store-input" placeholder="2026-12-28,14&#10;2026-12-29,9"></textarea>
          <div class="import-actions">
            <span id="store-import-status"></span>
            <button type="button" class="btn btn-mint" id="store-import-submit">Save import</button>
          </div>
        </div>
      </div>
    </section>

    <!-- Recent events -->
    <section class="section">
      <div class="panel">
        <div class="panel-head">
          <div>
            <div class="panel-title">Recent anonymous events</div>
            <div class="panel-sub">Latest 50 install/update pings · no IP addresses, usernames, device IDs, or sub-day timestamps</div>
          </div>
        </div>
        <div id="events-wrap" class="table-wrap"></div>
      </div>
    </section>

    <footer>
      <div>
        <strong>Privacy guarantee:</strong> Only event type, version(s), compile-time channel, UTC date, and a cleared per-event deduplication ID are stored. No heartbeats, sessions, or fingerprints.
      </div>
      <div id="footer-baseline"></div>
    </footer>
  </div>

  <script>
    const state = { days: 30, mode: "daily", data: null };

    const fmt = (n) => (n === null || n === undefined ? "—" : Number(n).toLocaleString());
    const esc = (s) => String(s ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");

    function setBanner(html, kind = "") {
      const el = document.getElementById("banner-area");
      if (!html) { el.innerHTML = ""; return; }
      el.innerHTML = '<div class="banner ' + kind + '">' + html + '</div>';
    }

    async function fetchAnalytics(days = state.days) {
      const btn = document.getElementById("refresh-btn");
      btn.disabled = true;
      try {
        const res = await fetch("/api/analytics?days=" + encodeURIComponent(days), { cache: "no-store" });
        if (res.status === 401) {
          window.location.href = "/dashboard";
          return;
        }
        if (!res.ok) {
          setBanner("Failed to load analytics (HTTP " + res.status + ").", "error");
          return;
        }
        state.data = await res.json();
        renderAll();
      } catch {
        setBanner("Network error while refreshing analytics.", "error");
      } finally {
        btn.disabled = false;
      }
    }

    async function syncGitHub() {
      const btn = document.getElementById("gh-refresh-btn");
      btn.disabled = true;
      btn.textContent = "Syncing…";
      try {
        const res = await fetch("/api/github-releases?refresh=1", { cache: "no-store" });
        if (!res.ok) {
          setBanner("GitHub sync failed (HTTP " + res.status + "). Showing cached data if available.", "warn");
        } else {
          await fetchAnalytics(state.days);
        }
      } catch {
        setBanner("Network error during GitHub sync.", "warn");
      } finally {
        btn.disabled = false;
        btn.textContent = "Sync GitHub";
      }
    }

    function renderAll() {
      const d = state.data;
      if (!d) return;

      const dt = new Date(d.generated_at);
      document.getElementById("last-refreshed").textContent =
        "Refreshed " + dt.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

      // Banners for baseline / legacy caveats
      const notes = [];
      if (d.baseline && d.baseline.present) {
        notes.push("Legacy KV baseline imported " + esc(d.baseline.imported_date) + " (" + fmt(d.baseline.total_installs) + " installs, " + fmt(d.baseline.total_versions_sum) + " last-reported). Historical dates and update counts before that import are not invented.");
      }
      if (d.kpis.legacy_events_count > 0) {
        notes.push(fmt(d.kpis.legacy_events_count) + " legacy client event(s) lack a deduplication ID.");
      }
      if (notes.length > 0) setBanner("<span>" + notes.join(" ") + "</span>", "");
      else setBanner("");

      // KPIs
      document.getElementById("kpi-installs").textContent = fmt(d.kpis.total_fresh_installs);
      document.getElementById("kpi-installs-note").textContent =
        d.baseline.present
          ? fmt(d.baseline.total_installs) + " baseline · " + fmt(d.kpis.tracked_fresh_installs) + " tracked in D1"
          : fmt(d.kpis.tracked_fresh_installs) + " tracked in D1";

      document.getElementById("kpi-updates").textContent = fmt(d.kpis.total_recorded_updates);
      document.getElementById("kpi-updates-note").textContent =
        d.kpis.unknown_origin_updates > 0
          ? fmt(d.kpis.unknown_origin_updates) + " from unknown previous version"
          : "All tracked updates have known source version";

      document.getElementById("kpi-population").textContent = fmt(d.kpis.estimated_install_population);
      document.getElementById("kpi-population-note").textContent =
        "Estimate only — not unique or active users";

      const ch = d.channels;
      const ghTot = ch.github.installs + ch.github.updates;
      const msTot = ch.microsoft_store.installs + ch.microsoft_store.updates;
      const unTot = ch.unknown.installs + ch.unknown.updates;
      document.getElementById("kpi-channels").textContent = fmt(ghTot + msTot + unTot);
      document.getElementById("kpi-channels-note").textContent =
        "GitHub " + fmt(ghTot) + " · Store " + fmt(msTot) + " · Unknown " + fmt(unTot);

      // Periods
      document.getElementById("p-today-i").textContent = fmt(d.kpis.periods.today.installs);
      document.getElementById("p-today-u").textContent = fmt(d.kpis.periods.today.updates);
      document.getElementById("p-week-i").textContent = fmt(d.kpis.periods.week.installs);
      document.getElementById("p-week-u").textContent = fmt(d.kpis.periods.week.updates);
      document.getElementById("p-month-i").textContent = fmt(d.kpis.periods.month.installs);
      document.getElementById("p-month-u").textContent = fmt(d.kpis.periods.month.updates);

      document.getElementById("legend-legacy").textContent =
        fmt(d.kpis.deduplicated_events_count) + " deduplicated · " + fmt(d.kpis.legacy_events_count) + " legacy";

      renderChart(d.series);
      renderVersions(d.version_distribution);
      renderMigrations(d.migrations);
      renderReleasePerf(d.release_performance);
      renderGitHub(d.github_releases);
      renderStore(d.store_acquisitions);
      renderEvents(d.recent_events);

      document.getElementById("footer-baseline").textContent =
        d.baseline.present ? "KV baseline: " + d.baseline.imported_date : "No KV baseline imported";
    }

    function renderChart(series) {
      const wrap = document.getElementById("chart-wrap");
      const tooltip = document.getElementById("chart-tooltip");
      const oldSvg = wrap.querySelector("svg");
      if (oldSvg) oldSvg.remove();
      const oldEmpty = wrap.querySelector(".empty");
      if (oldEmpty) oldEmpty.remove();

      if (!series || series.length === 0) {
        const div = document.createElement("div");
        div.className = "empty";
        div.innerHTML = "<strong>No timeline data yet</strong>Events recorded after D1 tracking begins will appear here.";
        wrap.appendChild(div);
        return;
      }

      const mode = state.mode;
      const getI = (pt) => mode === "cumulative" ? pt.cumulative_installs : pt.installs;
      const getU = (pt) => mode === "cumulative" ? pt.cumulative_updates : pt.updates;

      const W = 1000, H = 248;
      const pad = { top: 14, right: 16, bottom: 28, left: 40 };
      const plotW = W - pad.left - pad.right;
      const plotH = H - pad.top - pad.bottom;

      const maxVal = Math.max(4, ...series.map((pt) => Math.max(getI(pt), getU(pt))));
      const niceMax = Math.ceil(maxVal / 4) * 4;

      const xFor = (i) => pad.left + (series.length === 1 ? plotW / 2 : (i / (series.length - 1)) * plotW);
      const yFor = (v) => pad.top + plotH - (v / niceMax) * plotH;

      const pathFor = (getter) => series
        .map((pt, i) => (i === 0 ? "M" : "L") + xFor(i).toFixed(1) + "," + yFor(getter(pt)).toFixed(1))
        .join(" ");

      const areaFor = (getter) => pathFor(getter) +
        " L" + xFor(series.length - 1).toFixed(1) + "," + (pad.top + plotH).toFixed(1) +
        " L" + xFor(0).toFixed(1) + "," + (pad.top + plotH).toFixed(1) + " Z";

      let grid = "";
      for (let t = 0; t <= 4; t += 1) {
        const val = (niceMax / 4) * t;
        const y = yFor(val);
        grid += '<line x1="' + pad.left + '" y1="' + y + '" x2="' + (W - pad.right) + '" y2="' + y + '" stroke="rgba(255,255,255,0.06)" stroke-width="1"/>';
        grid += '<text x="' + (pad.left - 8) + '" y="' + (y + 4) + '" text-anchor="end" fill="#71717a" font-size="11">' + Math.round(val) + '</text>';
      }

      const step = Math.max(1, Math.ceil(series.length / 7));
      let xLabels = "";
      for (let i = 0; i < series.length; i += step) {
        xLabels += '<text x="' + xFor(i) + '" y="' + (H - 8) + '" text-anchor="middle" fill="#71717a" font-size="11">' + series[i].date.slice(5) + '</text>';
      }
      if ((series.length - 1) % step !== 0) {
        const last = series.length - 1;
        xLabels += '<text x="' + xFor(last) + '" y="' + (H - 8) + '" text-anchor="end" fill="#71717a" font-size="11">' + series[last].date.slice(5) + '</text>';
      }

      const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      svg.setAttribute("viewBox", "0 0 " + W + " " + H);
      svg.setAttribute("preserveAspectRatio", "none");
      svg.innerHTML =
        grid + xLabels +
        '<path d="' + areaFor(getI) + '" fill="rgba(92,224,168,0.08)"/>' +
        '<path d="' + pathFor(getI) + '" fill="none" stroke="#5ce0a8" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>' +
        '<path d="' + pathFor(getU) + '" fill="none" stroke="#7aa2f7" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>' +
        '<line id="hover-line" x1="0" y1="' + pad.top + '" x2="0" y2="' + (pad.top + plotH) + '" stroke="rgba(255,255,255,0.22)" stroke-width="1" visibility="hidden"/>' +
        '<circle id="hover-i" r="4" fill="#5ce0a8" stroke="#09090b" stroke-width="2" visibility="hidden"/>' +
        '<circle id="hover-u" r="4" fill="#7aa2f7" stroke="#09090b" stroke-width="2" visibility="hidden"/>';

      wrap.insertBefore(svg, tooltip);

      const hoverLine = svg.querySelector("#hover-line");
      const dotI = svg.querySelector("#hover-i");
      const dotU = svg.querySelector("#hover-u");

      svg.addEventListener("mousemove", (e) => {
        const rect = svg.getBoundingClientRect();
        const relX = ((e.clientX - rect.left) / rect.width) * W;
        const idx = Math.max(0, Math.min(series.length - 1, Math.round(((relX - pad.left) / plotW) * (series.length - 1))));
        const pt = series[idx];
        const x = xFor(idx);
        const yi = yFor(getI(pt));
        const yu = yFor(getU(pt));

        hoverLine.setAttribute("x1", x);
        hoverLine.setAttribute("x2", x);
        hoverLine.setAttribute("visibility", "visible");
        dotI.setAttribute("cx", x); dotI.setAttribute("cy", yi); dotI.setAttribute("visibility", "visible");
        dotU.setAttribute("cx", x); dotU.setAttribute("cy", yu); dotU.setAttribute("visibility", "visible");

        tooltip.innerHTML =
          '<div class="tooltip-date num">' + esc(pt.date) + '</div>' +
          '<div class="tooltip-row num"><span><span class="dot mint"></span> Installs</span><strong>' + fmt(getI(pt)) + '</strong></div>' +
          '<div class="tooltip-row num"><span><span class="dot blue"></span> Updates</span><strong>' + fmt(getU(pt)) + '</strong></div>' +
          (pt.legacy > 0 ? '<div class="tooltip-row num"><span><span class="dot amber"></span> Legacy</span><strong>' + fmt(pt.legacy) + '</strong></div>' : "");
        const leftPx = (x / W) * rect.width;
        tooltip.style.left = Math.min(rect.width - 170, Math.max(8, leftPx + 14)) + "px";
        tooltip.style.top = "14px";
        tooltip.style.opacity = "1";
      });

      svg.addEventListener("mouseleave", () => {
        hoverLine.setAttribute("visibility", "hidden");
        dotI.setAttribute("visibility", "hidden");
        dotU.setAttribute("visibility", "hidden");
        tooltip.style.opacity = "0";
      });
    }

    function renderVersions(list) {
      const el = document.getElementById("version-bars");
      if (!list || list.length === 0) {
        el.innerHTML = '<div class="empty"><strong>No version data yet</strong>Install pings and imported baselines will appear here.</div>';
        return;
      }
      const maxCount = Math.max(1, ...list.map((v) => v.count));
      el.innerHTML = list.map((v, idx) => {
        const w = Math.max(2, (v.count / maxCount) * 100);
        return '<div class="bar-row">' +
          '<span class="bar-ver num">v' + esc(v.version) + '</span>' +
          '<div class="bar-track"><div class="bar-fill ' + (idx === 0 ? "" : "older") + '" style="width:' + w.toFixed(1) + '%"></div></div>' +
          '<span class="bar-meta num"><strong>' + fmt(v.count) + '</strong> · ' + v.share.toFixed(1) + '%</span>' +
        '</div>';
      }).join("");
    }

    function renderMigrations(list) {
      const el = document.getElementById("migrations-wrap");
      if (!list || list.length === 0) {
        el.innerHTML = '<div class="empty"><strong>No recorded updates yet</strong>Version-to-version transitions start accruing when D1 tracking is active.</div>';
        return;
      }
      el.innerHTML = '<table><thead><tr><th>Transition</th><th class="right">Count</th><th class="right">Share</th></tr></thead><tbody>' +
        list.map((m) => {
          const from = m.from === "unknown" ? "unknown" : "v" + m.from;
          return '<tr><td class="num"><strong>' + esc(from) + ' → v' + esc(m.to) + '</strong></td>' +
            '<td class="right num">' + fmt(m.count) + '</td>' +
            '<td class="right num">' + m.share.toFixed(1) + '%</td></tr>';
        }).join("") +
        '</tbody></table>';
    }

    function renderReleasePerf(list) {
      const el = document.getElementById("release-perf-wrap");
      if (!list || list.length === 0) {
        el.innerHTML = '<div class="empty"><strong>No release metrics yet</strong>Add releases via GitHub sync or record version pings.</div>';
        return;
      }
      const badgeFor = (status) => {
        if (status === "complete") return '<span class="badge mint">Complete</span>';
        if (status === "in_progress") return '<span class="badge blue">In progress</span>';
        return '<span class="badge neutral">Predates tracking</span>';
      };
      el.innerHTML = '<table><thead><tr>' +
        '<th>Version</th><th>Release date</th><th>Status</th>' +
        '<th class="right">Day 0 installs</th><th class="right">Day 0 updates</th>' +
        '<th class="right">7d installs</th><th class="right">7d updates</th>' +
        '<th class="right">GH downloads</th>' +
        '</tr></thead><tbody>' +
        list.map((r) => {
          const src = r.date_source === "github_release" ? "GH" : r.date_source === "first_seen" ? "seen" : "";
          return '<tr>' +
            '<td class="num"><strong>v' + esc(r.version) + '</strong></td>' +
            '<td class="num">' + esc(r.release_date || "—") + (src ? ' <span style="color:var(--text-muted);font-size:11px">(' + src + ')</span>' : "") + '</td>' +
            '<td>' + badgeFor(r.window_status) + '</td>' +
            '<td class="right num">' + fmt(r.day0_installs) + '</td>' +
            '<td class="right num">' + fmt(r.day0_updates) + '</td>' +
            '<td class="right num">' + fmt(r.first7d_installs) + '</td>' +
            '<td class="right num">' + fmt(r.first7d_updates) + '</td>' +
            '<td class="right num">' + fmt(r.github_installer_downloads) + '</td>' +
          '</tr>';
        }).join("") +
        '</tbody></table>';
    }

    function renderGitHub(gh) {
      const el = document.getElementById("gh-wrap");
      const sub = document.getElementById("gh-sub");
      if (gh && gh.last_fetched_unix) {
        const ts = new Date(gh.last_fetched_unix * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
        sub.textContent = "Installer assets only (no checksums/source) · cached " + ts + " · total " + fmt(gh.total_installer_downloads);
      }
      if (!gh || !gh.releases || gh.releases.length === 0) {
        el.innerHTML = '<div class="empty"><strong>No cached GitHub release data</strong>Click Sync GitHub to fetch installer asset downloads for ' + esc(gh?.repo || "andrews257/Kaze") + '.</div>';
        return;
      }
      el.innerHTML = '<table><thead><tr><th>Release</th><th>Published</th><th class="right">Installer downloads</th></tr></thead><tbody>' +
        gh.releases.map((r) => '<tr>' +
          '<td class="num"><strong>' + esc(r.tag_name) + '</strong>' + (r.prerelease ? ' <span class="badge amber">Pre</span>' : "") + '</td>' +
          '<td class="num">' + esc(r.published_date) + '</td>' +
          '<td class="right num"><strong>' + fmt(r.installer_downloads) + '</strong></td>' +
        '</tr>').join("") +
        '</tbody></table>';
    }

    function renderStore(store) {
      const el = document.getElementById("store-wrap");
      if (!store || !store.available) {
        el.innerHTML = '<div class="empty"><strong>Microsoft Store data unavailable</strong>Partner Center acquisitions are not connected automatically. Click Import to load a CSV/JSON export manually.</div>';
        return;
      }
      el.innerHTML = '<div style="margin-bottom:10px;font-size:12.5px;color:var(--text-secondary);">Total imported acquisitions: <strong class="num" style="color:var(--text);">' + fmt(store.total_acquisitions) + '</strong></div>' +
        '<div class="table-wrap"><table><thead><tr><th>Date (UTC)</th><th>Source</th><th class="right">Acquisitions</th></tr></thead><tbody>' +
        store.rows.slice(0, 12).map((r) => '<tr>' +
          '<td class="num"><strong>' + esc(r.report_date) + '</strong></td>' +
          '<td><span class="badge neutral">' + esc(r.source) + '</span></td>' +
          '<td class="right num">' + fmt(r.acquisitions) + '</td>' +
        '</tr>').join("") +
        '</tbody></table></div>';
    }

    function renderEvents(list) {
      const el = document.getElementById("events-wrap");
      if (!list || list.length === 0) {
        el.innerHTML = '<div class="empty"><strong>No anonymous events recorded yet</strong>Incoming /ping requests will appear here with UTC date buckets only.</div>';
        return;
      }
      el.innerHTML = '<table><thead><tr><th>Type</th><th>Version</th><th>Channel</th><th>UTC Date</th><th>Tracking</th></tr></thead><tbody>' +
        list.map((ev) => {
          const isInst = ev.event_type === "install";
          const ver = isInst ? "v" + ev.version : ((ev.from_version === "unknown" || !ev.from_version ? "unknown" : "v" + ev.from_version) + " → v" + ev.version);
          const chLabel = ev.channel === "microsoft_store" ? "Microsoft Store" : ev.channel === "github" ? "GitHub" : "Unknown";
          return '<tr>' +
            '<td><span class="badge ' + (isInst ? "mint" : "blue") + '">' + (isInst ? "Install" : "Update") + '</span></td>' +
            '<td class="num"><strong>' + esc(ver) + '</strong></td>' +
            '<td>' + esc(chLabel) + '</td>' +
            '<td class="num">' + esc(ev.event_date) + '</td>' +
            '<td><span class="badge ' + (ev.is_legacy ? "amber" : "neutral") + '">' + (ev.is_legacy ? "Legacy" : "Deduplicated") + '</span></td>' +
          '</tr>';
        }).join("") +
        '</tbody></table>';
    }

    // Controls
    document.querySelectorAll("[data-days]").forEach((btn) => {
      btn.addEventListener("click", () => {
        document.querySelectorAll("[data-days]").forEach((b) => b.classList.remove("active"));
        btn.classList.add("active");
        state.days = Number(btn.getAttribute("data-days")) || 30;
        fetchAnalytics(state.days);
      });
    });

    document.querySelectorAll("[data-mode]").forEach((btn) => {
      btn.addEventListener("click", () => {
        document.querySelectorAll("[data-mode]").forEach((b) => b.classList.remove("active"));
        btn.classList.add("active");
        state.mode = btn.getAttribute("data-mode") || "daily";
        if (state.data) renderChart(state.data.series);
      });
    });

    document.getElementById("refresh-btn").addEventListener("click", () => fetchAnalytics(state.days));
    document.getElementById("gh-refresh-btn").addEventListener("click", syncGitHub);

    const logoutBtn = document.getElementById("logout-btn");
    if (logoutBtn) {
      logoutBtn.addEventListener("click", async () => {
        await fetch("/api/auth/logout", { method: "POST" });
        window.location.href = "/dashboard";
      });
    }

    const storeToggle = document.getElementById("store-toggle-btn");
    const storeBox = document.getElementById("store-import-box");
    storeToggle.addEventListener("click", () => { storeBox.hidden = !storeBox.hidden; });

    document.getElementById("store-import-submit").addEventListener("click", async () => {
      const raw = document.getElementById("store-input").value.trim();
      const status = document.getElementById("store-import-status");
      if (!raw) { status.textContent = "Paste CSV or JSON first."; return; }
      let rows;
      if (raw.startsWith("[")) {
        try { rows = JSON.parse(raw); } catch { status.textContent = "Invalid JSON."; return; }
      } else {
        rows = raw.split(/\\r?\\n/).map((line) => line.trim()).filter(Boolean).map((line) => {
          const parts = line.split(",").map((p) => p.trim());
          return { date: parts[0], acquisitions: Number(parts[1]), source: "manual_import" };
        });
      }
      status.textContent = "Importing…";
      try {
        const res = await fetch("/api/store-acquisitions", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ rows }),
        });
        const body = await res.json().catch(() => ({}));
        if (!res.ok) {
          status.textContent = body.error || ("Error " + res.status);
          return;
        }
        status.textContent = "Imported " + body.imported + " row(s).";
        document.getElementById("store-input").value = "";
        await fetchAnalytics(state.days);
      } catch {
        status.textContent = "Network error.";
      }
    });

    fetchAnalytics(state.days);
  </script>
</body>
</html>`;
}
