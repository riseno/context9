# Going live on Laravel Cloud

**Performed by the owner only. Not done by the implementer.**

Milestone 5 ends deploy-ready: nothing here has been done. No Cloud account, repository remote, domain, OAuth app, key or deploy exists, and this is the only file where creating one is a to-do. Do the steps in order; each says what to do, where, the values, and how to see that it worked. [LARAVEL-CLOUD.md](LARAVEL-CLOUD.md) has the reasons and the settings in full; [COSTS.md](../COSTS.md) the money; [RUNBOOK.md](RUNBOOK.md) what to do when something fails afterwards.

Values used below come from COSTS.md: **plan Starter**, App cluster **Flex 2 GiB**, Postgres **0.25 to 1 CU**, Cloud spending limit **$60 a month**, OpenRouter key credit limit **$30** with a low balance alert, `LIBRARY_CAP=300`. About **$50 a month** after the plan's credits with the seed list. That cap is past what 1 CU keeps in memory (about 250 libraries): seed with `library:seed --limit 200` first, then look, as [COSTS.md](../COSTS.md#the-seeded-launch-corpus) says ([RUNBOOK.md](RUNBOOK.md#seeding) has the steps).

**Warning: seeding ends the off-platform backup on Starter.** The dump is 1.39 GB at 200 seeds and 1.81 GB at 260; Flex 2 GiB has disk for about 0.3 GB while it indexes (about 66,000 snippets). Choose what to do before seeding: [COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit). On-demand indexing stays **off** until the client-IP check of step 8 passes.

## 1. The Cloud account and the application

- **Who:** you, at <https://cloud.laravel.com>.
- Create an account and an organisation on the **Starter** plan (the first month is free). Create an application; pick the **region** nearest your callers, and keep it for the database (a region cannot be changed later).
- **Check:** the dashboard shows an empty application.

## 2. The repository

- **Who:** you. Pushing it is your decision, made here: create a **private** GitHub repository, add it as a remote, and push the branch to deploy (`git remote add origin …`; `git push origin m5-hosting` or the branch you merge to).
- In Cloud, connect GitHub with **Read-only repository access** on, pick the repository and the deploy branch.
- Set the commands from [LARAVEL-CLOUD.md](LARAVEL-CLOUD.md#commands): build `node -v && npm ci --audit false`, `npm run build`, `cargo build --release` (Cloud's pre-filled ones, with `node -v &&` in front); start `context9-server`; deploy `context9-server migrate --force`; health check path `/up`.
- **Check:** the environment's Commands page shows those four, and the build log's first line reads `v22.x` (if not, set Node 22 in the dashboard).

## 3. Serverless Postgres

- **Who:** you, in the environment's Resources.
- Attach **Serverless Postgres**: version **17**, the **same region** as the compute, the **Prod** history preset (7 days of point-in-time restore), autoscaling from **0.25 CU** to **1 CU** (Starter's ceiling). Use the direct host Cloud injects as `DATABASE_URL`, not the `-pooler` host.
- **Check:** `DATABASE_URL` appears in the environment's variables; the database page shows the earliest restore point (note it, [RESTORE-DRILL.md](RESTORE-DRILL.md) wants it).

## 4. Variables and secrets

- **Who:** you, on your own machine and in the environment's Variables and Secrets.
- Paste [`deploy/cloud.env.example`](../../deploy/cloud.env.example) into the custom variables and fill in the empty ones. Generate each secret on your machine as [LARAVEL-CLOUD.md](LARAVEL-CLOUD.md#variables-and-secrets) says: `INGEST_ADMIN_TOKEN` and `INGEST_WEBHOOK_SECRET` with `openssl rand -hex 32`.
- `OPERATOR_GITHUB_IDS`: the numeric id of each operator (`https://api.github.com/users/<login>` shows `id`).
- `EMBEDDINGS_API_KEY`: an OpenRouter key created with a **credit limit of $30** on the key itself (OpenRouter's key settings; [COSTS.md](../COSTS.md) shows how the figure comes from the app's caps).
- `GITHUB_TOKEN`: a personal access token with **no scopes**, from github.com/settings/tokens.
- The off-platform copy (off since 2026-12-26, see [RUNBOOK.md](RUNBOOK.md#operating-on-laravel-cloud); skip unless you bring it back): a bucket on Cloudflare R2 or Backblaze B2, a write-only key for it, `BACKUP_S3_ENDPOINT`, `BACKUP_S3_BUCKET`, `BACKUP_S3_ACCESS_KEY_ID`, `BACKUP_S3_SECRET_ACCESS_KEY`, and the public half of a gpg keypair made on your machine as [RESTORE-DRILL.md](RESTORE-DRILL.md#the-encrypted-copy-outside-cloud-the-second) says, in `BACKUP_GPG_PUBLIC_KEY`. Keep the private half off Cloud, in two places. Set the bucket's lifecycle rule to delete after **7 days**.
- **Never copy a local `APP_KEY`:** Cloud generates one for the environment.
- **First deploy:** press Deploy in the environment. The server starts without the OAuth values; nothing but sign-in needs them.
- **Check:** in the Commands tab (which needs that running deployment), `context9-server config:check` lists one line, naming `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET` (made in step 7), and nothing else.

## 5. Spending limits

- **Who:** you. On the Cloud organisation (Billing, Spending limits): **$60 a month**. On OpenRouter: the **$30** credit limit of step 4; buy **$30** of credits with **auto top-up off**, and under Settings → Notifications turn on the **Low balance alert** at **$25**. Honest use is cents a month, so that email means someone is spending the key: it arrives after the first $5.
- **Check:** both show on their pages.

## 6. The domain

- **Who:** you, at your DNS provider, and in the environment's Domains.
- Add the custom domain; create the DNS records exactly as Cloud shows them; Cloud issues and renews the TLS certificate. In **Network**, turn **HSTS on** (after the domain works), keep **path blocking on**, **Markdown for Agents off**, and edge rate limiting off ([LARAVEL-CLOUD.md](LARAVEL-CLOUD.md#edge-network)). Set `APP_URL` to `https://<domain>` if Cloud has not.
- **Check:** `curl -sI https://<domain>/up` answers 200 over TLS.

## 7. The GitHub OAuth app

- **Who:** you, at github.com/settings/developers.
- Create an OAuth app: homepage `https://<domain>`, callback `https://<domain>/auth/github/callback`. Put its id and secret in `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`, and **redeploy** (a variable change needs one).
- **Check:** `https://<domain>/login` has a working "Continue with GitHub".

## 8. First-boot checks

Do these in this order after the first successful deploy. Anything that fails: [RUNBOOK.md](RUNBOOK.md), "Operating on Laravel Cloud".

- **The build and the deploy step.** The deployment's build time against 15 minutes (BUILD.md measured 2.2 minutes cold at 4 CPUs; Cloud's builder is unverified), and that the deploy command printed "<n> migrations ran." (30 on an empty database) or "No pending migrations found.".
- **Health.** `curl https://<domain>/up`, then `curl https://<domain>/ready`: expect `ready: true`. A degraded embedder means the OpenRouter key or its limit is wrong.
- **The tools.** In the Commands tab: `context9-server config:check` (nothing listed now), `git --version` (2.37 or newer), `pg_dump --version` (18), `gpg --version`.
- **Client IP (C1).** From two different networks (home Wi-Fi and a phone hotspot) call `https://<domain>/api/v2/libs/search?libraryName=react` and compare `X-RateLimit-Remaining`: the two counters must be independent, and a forged `X-Forwarded-For: 9.9.9.9` must change nothing. If they are shared, set the fallback `TRUSTED_PROXIES` from [LARAVEL-CLOUD.md](LARAVEL-CLOUD.md#client-ip-c1) and redeploy. Run the check again after setting it.
- **Turn on on-demand**, only once the client-IP check has passed: set `ONDEMAND_ENABLED=true` and redeploy. Until then everyone shares one quota, or chooses their own address, at no cost. `config:check` must still list nothing. From here a lookup of an unknown library starts an index run, so `hostile.sh` below, which asks for `chalk`, does too: expect it in `/admin/status`, or take it down.
- **Does the edge keep a caller's request id (T17-R2).** Send `curl -H "Cloud-Request-ID: probe-$RANDOM" https://<domain>/up` and one `/api/v2/libs/search` call, then search the environment's **Logs** page for the probe value. If it appears as the request's id, Cloud keeps a caller's id: write that in LARAVEL-CLOUD.md ("Logs") and raise it with the framework.
- **The pages (Task 14).** Open `/submit`, `/report`, `/admin/queue` and `/admin/status` once, signed in as an operator. They have only been tested with the framework's fakes.
- **WAF false positives.** Send a handful of questions with code in them (a snippet with `<script>`, a SQL fragment, a path with `../`) through `/api/v2/context` and `/mcp` and look for `403`s that come from the edge rather than the app (an edge 403 has no `X-Context9-*` header and no JSON body).
- **Hostile traffic.** `deploy/hostile.sh --remote https://<domain>` from your machine: the subset that is safe against a real host (the client-IP counters, `/metrics` closed, a 10 MB body refused, a malformed key, the CSRF check). No floods, no kills, no pausing. Every line must be PASS.
- **Login and a key.** Sign in with GitHub, create an API key on `/account`, and use it from one MCP client (`Authorization: Bearer ctx9sk-…` or the client's key setting) for `resolve-library-id` and `query-docs`.
- **The first library.** As the operator, add a first library (`/submit` or `context9-server library:add …` in the Commands tab) and watch `/admin/status` until its run finishes; then ask `/api/v2/context` for it.
- **The first backup and a restore drill** (only while the off-platform copy is on). In the Commands tab run `context9-server backup:run`; check the object in the bucket; fetch it and run `deploy/restore-drill.sh <object> <private-key-file>` on your machine ([RESTORE-DRILL.md](RESTORE-DRILL.md#the-restore-drill)). This passes on an empty database; a seeded one does not fit (the warning at the top). Record the drill in that file, and the earliest point-in-time restore point from step 3.
- **Alerts.** Set `ALERT_WEBHOOK_URL`, redeploy, and send the webhook a message of your own from your machine (`curl -d test "$ALERT_WEBHOOK_URL"`) to see where it lands: the app raises an alert only for a real condition ([RUNBOOK.md](RUNBOOK.md#metrics-and-alerts) lists them), so the first real one is its test.

## 9. Afterwards

- Milestone 6's production steps (django, re-indexing, seeding, HSTS): [LAUNCH.md](LAUNCH.md).
- Making the repository public, the first release and funding: [GO-PUBLIC.md](GO-PUBLIC.md).
- Watch [COSTS.md](../COSTS.md#growth-triggers): `context9_libraries` against the cap, Postgres CPU, the month's bill against $60, and OpenRouter's low balance email (find the spender before topping up).
- To host on your own machine instead of Cloud, see the Hosting section of [QUICKSTART.md](../QUICKSTART.md#hosting): `deploy/compose.prod.yaml` behind Caddy. These steps do not apply to it.
