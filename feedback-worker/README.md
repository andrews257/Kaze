# Kaze feedback delivery

The Worker receives reports at `/report` and forwards them to one Discord channel. The Kaze build contains the public Worker hostname. Cloudflare stores the Discord webhook as a secret.

## Deploy the Worker

From the repository root, run these commands in PowerShell. Use a supported Node.js version and sign in to the Cloudflare account that will host the Worker.

```powershell
Set-Location feedback-worker
npx.cmd wrangler@4 login
npx.cmd wrangler@4 deploy
```

If Wrangler asks you to register a `workers.dev` subdomain, choose one for your account. Copy the public URL printed by the deploy command.

In the Cloudflare dashboard, open **Workers & Pages → kaze-feedback → Settings → Variables and Secrets → Add**. Choose **Secret**, enter `DISCORD_WEBHOOK_URL` as the name, paste the Discord webhook into **Value**, then select **Deploy**. The secret belongs in that value field.

## Build Kaze with the public URL

Kaze builds and installers default to `https://kaze-feedback.kaze-feedback-app.workers.dev/report`. From the repository root, build with `cargo build --release --locked`. To test a different Worker, set `KAZE_FEEDBACK_URL` in the same PowerShell session before building. Keep `/report` at the end.

```powershell
$env:KAZE_FEEDBACK_URL = 'https://kaze-feedback.YOUR-SUBDOMAIN.workers.dev/report'
cargo build --release --locked
```

Open **Settings → Feedback** in the new build and send a short test report. A successful submission shows **Report sent** and clears the draft. When delivery fails, the app retains the draft.

## Anonymous Report-ID replies

1. **Create the KV namespace** (one-time setup):
   ```powershell
   Set-Location feedback-worker
   npx.cmd wrangler@4 kv namespace create FEEDBACK_REPLIES
   ```
   Uncomment the `[[kv_namespaces]]` block in `wrangler.toml`, paste the returned `id`, and redeploy:
   ```powershell
   npx.cmd wrangler@4 deploy
   ```
2. **Set the admin secret** (never commit this or put it in Kaze):
   ```powershell
   npx.cmd wrangler@4 secret put ADMIN_REPLY_SECRET
   ```
   Pick any long random passphrase (e.g. from a password manager).
3. **Send a reply** to a Report ID shown in the Discord embed footer (e.g. `8f3a-c912`):
   ```powershell
   $worker = "https://kaze-feedback.YOUR-SUBDOMAIN.workers.dev"
   $secret = Read-Host -Prompt "ADMIN_REPLY_SECRET"
   $body = @{ id = "8f3a-c912"; message = "Thanks! Fixed in the next update." } | ConvertTo-Json
   Invoke-RestMethod -Method Post -Uri "$worker/admin/reply" `
       -Headers @{ Authorization = "Bearer $secret" } `
       -ContentType "application/json" -Body $body
   ```
   Replies stay in KV for 60 days and appear automatically inside the user's **Settings → Feedback** tab the next time Kaze checks for replies (on startup or when they open Feedback).

## Anonymous install / version counts

The Worker also exposes `POST /ping` (public, rate-limited) and `GET /stats` (secret-protected) to count anonymous installs and updates per version in `FEEDBACK_REPLIES` under `stats:versions`. No IP addresses, usernames, device IDs, or timestamps are stored.

1. **Set the stats secret** (never commit this or put it in Kaze):
   ```powershell
   Set-Location feedback-worker
   npx.cmd wrangler@4 secret put STATS_SECRET
   npx.cmd wrangler@4 deploy
   ```
2. **Check the counts:**
   ```powershell
   $worker = "https://kaze-feedback.YOUR-SUBDOMAIN.workers.dev"
   $secret = Read-Host -Prompt "STATS_SECRET"
   Invoke-RestMethod -Method Get -Uri "$worker/stats" `
       -Headers @{ Authorization = "Bearer $secret" }
   ```
   - `total_known_users`: sum of `versions` (people who installed or updated and have not updated past that version).
   - `versions`: how many known installs are on each version.
   - `installs`: how many brand-new installs started on each version.
