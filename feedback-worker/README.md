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
