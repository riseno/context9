# Hosting context9 on Laravel Cloud

The hosted profile: what to click and type in Laravel Cloud, with the values. Nothing here has been done yet: the milestone ends deploy-ready, and [GO-LIVE.md](GO-LIVE.md) is the order the owner performs it in. Facts about Cloud come from its documentation, read on 2026-12-24 (<https://laravel.com/cloud/docs>); what no document states is marked **unverified** and is listed again under [What is unverified until a real deploy](#what-is-unverified-until-a-real-deploy). To host on your own machine instead, see [Self-host instead](#self-host-instead).

## Plan choice

| | Starter | Growth |
| --- | --- | --- |
| Fee | $5 a month, with $5 of credits | $20 a month, with $5 of credits |
| Compute | one App cluster (Flex, 1 replica) | App cluster (1 to 10 replicas) and worker clusters |
| Postgres | up to 1 CU | up to 4 CU |
| Logs kept | 1 day | 7 days |

**Recommended: Starter**, App cluster Flex 2 GiB and Serverless Postgres at 0.25 CU minimum, 1 CU maximum: about **$50 a month** for the seed list (260 libraries) and 10,000 queries a day; Growth with Postgres held at 2 CU is about $222. The arithmetic, the measured capacity (about 250 libraries in 1 CU's memory, which the decided `LIBRARY_CAP=300` passes) and the signals for moving to Growth are in [COSTS.md](../COSTS.md). Set a Cloud spending limit of $60 a month.

Worker clusters and autoscaling are Growth features, so on Starter one cluster does everything and a hostile on-demand clone shares CPU, memory and disk with the web server; Growth separates them.

## Clusters

Cloud runs one build per environment and starts it as processes on each cluster. context9 needs four processes: the web server (`context9-server`), the queue worker for indexing (`queue:work --queue=indexing,default`), the queue worker for on-demand libraries (`queue:work --queue=ondemand`) and the scheduler (`schedule:work`). Keeping `ondemand` apart from `indexing` means a flood of lookups never delays an operator's re-index.

**Starter.** One App cluster, size Flex, 1 replica, **scale to zero off**: a sleeping App cluster stops its background processes (a queued job does not wake it), and our database-queue workers keep Postgres awake anyway, so sleeping saves nothing.
- Background processes: a queue worker for `indexing,default`, and a queue worker for `ondemand`.
- The Scheduler toggle on.

**Growth.**
- App cluster: web only, autoscaling 1 to N replicas.
- Worker cluster `indexing`: a queue worker for `indexing,default`, and the Scheduler toggle. Stays awake.
- Worker cluster `ondemand`: a queue worker for `ondemand`. Stays awake.
- Every cluster has 1 replica except the App cluster. A configured process runs on every replica of its cluster, so a second replica of a worker cluster would run the scheduler twice.

**Workers.** Cloud's queue-worker form passes the connection, `--queue`, `--sleep` and a process count, and nothing else. Our worker wants `--concurrency=2` (indexing) and `--concurrency=1` (on-demand), the settings the compose files and `scripts/stack.sh` use, so add each as a **custom background process** instead:

```
context9-server queue:work --queue=indexing,default --concurrency=2
context9-server queue:work --queue=ondemand --concurrency=1
```

A custom process is restarted when it exits. Cloud also restarts queue workers after every deploy, which a custom process gets as well because the whole cluster is replaced.

**Sizes.** Starter: **Flex 2 GiB** (1 vCPU, 1 GB of disk, the floor from the disk below). Growth: App cluster **Flex 1 GiB** (web only), `indexing` cluster **Flex 2 GiB**, `ondemand` cluster **Flex 1 GiB** (its 512 MB of disk is tight; take 2 GiB if a run fails with "no space left"). Postgres: **minimum 0.25 CU**, maximum **1 CU** on Starter and 4 CU on Growth; memory is what limits the corpus (COSTS.md), so raise the minimum, not the compute size, when `context9_libraries` nears the cap.

## Commands

| Setting | Value |
| --- | --- |
| Build | `node -v && npm ci --audit false`, `npm run build`, `cargo build --release` (Cloud's pre-filled commands, with `node -v &&` in front) |
| Start | `context9-server` |
| Deploy | `context9-server migrate --force` |
| Health check path | `/up` |

Measured against the 15-minute limit ([BUILD.md](BUILD.md)): a cold build takes 2.2 minutes at 4 CPUs and 3.9 minutes at 2, a warm one half a minute, so the commands stay Cloud's defaults and nothing needs cutting. Cloud's build ignores `.node-version` and `.nvmrc` (they pin development to 22); it builds on Node 26 (the default for new environments) and `npm run build` is green there, with the same files as on 22 ([NODE.md](../m7/NODE.md)). The first line of the build log says which Node ran. The repository pins the toolchain in `rust-toolchain.toml` (`1.100`, minimal profile; the install costs about 10 seconds when Cloud's stable is another version). `scripts/check-deploy-step.sh` shows the deploy command migrating once, doing nothing the second time and failing a failed migration.

Cloud finds the Rust toolchain from the `laravel-rust` dependency and copies the binaries from the release output to `/var/www/bin`, which is on the `PATH`, so the start command is the binary's name (`Cargo.toml` has `default-run = "context9-server"`). The deploy command runs once per deploy, before the new version takes traffic, with a 15-minute limit; a failure cancels the rollout. Migrations only go forward, so a rollback (redeploy an earlier commit) changes the code and never the schema. `/up` answers 200 whenever the process runs; `/ready` is the deeper check ([RUNBOOK.md](RUNBOOK.md)).

## Variables and secrets

Paste [`deploy/cloud.env.example`](../../deploy/cloud.env.example) into the environment's custom variables, and fill in the empty ones.

Cloud sets these itself, and a custom variable would override it, so the file sets none: `APP_KEY` (generated for the environment; never copy a local key), `APP_ENV=production`, `APP_DEBUG=false`, `APP_URL`, `DATABASE_URL` (once Postgres is attached), `LARAVEL_CLOUD`, `LOG_CHANNEL` and `CACHE_STORE=database`.

Fixed in the file: `SESSION_DRIVER=database` (our `sessions` table; without it Cloud keeps sessions in an encrypted cookie), `SESSION_ENCRYPT=true`, `QUEUE_CONNECTION=database` (no Valkey, no managed queue: they would need the `redis` or `sqs` cargo features), `ONDEMAND_ENABLED=false` (set it to `true` only after the client-IP check of GO-LIVE step 8 passes), `LIBRARY_CAP=300`, `QUERY_EMBED_TOKENS_PER_DAY=2000000`, and the embeddings profile below.

The secrets. Create each on your own machine, store it in Cloud's Secrets Manager and link it to the environment, or set it as an environment variable. A `${NAME}` reference to a secret resolves to empty, so never build one variable from another secret.

| Name | Where it comes from |
| --- | --- |
| `INGEST_ADMIN_TOKEN` | `openssl rand -hex 32`. The bearer token of `/api/v2/ingest` and the operator API. |
| `INGEST_WEBHOOK_SECRET` | `openssl rand -hex 32`. Signs the repository-push webhook. |
| `GITHUB_TOKEN` | A personal access token with **no scopes**, from github.com/settings/tokens: 5,000 API calls an hour instead of 60. Production refuses to start without it while `ONDEMAND_ENABLED` is true. |
| `EMBEDDINGS_API_KEY` | An OpenRouter key, created with a **credit limit** on the key itself. |
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` | The GitHub OAuth app (GO-LIVE step 7); its callback URL is `https://<domain>/auth/github/callback`. |
| `ALERT_WEBHOOK_URL` | An ntfy, Slack or Discord webhook; its path is often its secret. |

`OPERATOR_GITHUB_IDS` is not a secret: the numeric GitHub ids of the operators, comma-separated (`https://api.github.com/users/<login>` shows `id`).

`METRICS_TOKEN` stays **unset** here, so `/metrics` answers 404; Cloud has metrics of its own. `context9-server config:check` (Commands tab) lists what production would refuse to start with.

### Embeddings

The hosted profile is OpenRouter's `qwen/qwen3-embedding-8b`, asked for 1024-dimension vectors:

```
EMBEDDINGS_URL=https://openrouter.ai/api/v1
EMBEDDINGS_MODEL=qwen/qwen3-embedding-8b
EMBEDDINGS_DIMENSIONS=1024
EMBEDDINGS_REQUEST_DIMENSIONS=1024
EMBEDDINGS_QUERY_TIMEOUT_SECONDS=5
```

The file sets nomic's task prefixes too (`search_document: ` and `search_query: `, each ending in a space: `config:check` refuses a prefix that does not, as Cloud's editor may trim it); an empty prefix counts as unset, so the prefixes cannot be set to nothing for a nomic model, and another model gets none unless they are set. See [eval/RESULTS.md](../eval/RESULTS.md), "M5 hosted profile", for the measurement that picked them. A prefix is not part of the embedding space, so **changing a prefix later needs a `library:reembed` after labelling the versions stale**: `library:reembed` picks versions by their space, so label them with `UPDATE library_versions SET embedding_space = NULL;` (in the database's SQL console; they answer from full text until their run finalizes), then follow [QUICKSTART](../QUICKSTART.md), "Switching the embedding model", from step 4.

If OpenRouter is down or the key is exhausted, a query's embedding fails within 5 seconds and the answer comes from full text alone (`X-Context9-Degraded: lexical`); indexing retries. `/ready` says `degraded` for the embedder. Size the key's credit limit as [COSTS.md](../COSTS.md) does, from what the app's caps let a hostile caller spend in a day (`QUERY_EMBED_TOKENS_PER_DAY`, the on-demand caps) times the days until you notice, and turn on OpenRouter's low balance alert.

## Postgres

Attach **Serverless Postgres**, version **17** (the version the tests run against; Cloud offers 17, 18 and 19), in the **same region as the compute**, with the **Prod** history preset: 7 days of point-in-time restore. The CU range is 0.25 to 1 on Starter and 0.25 to 4 on Growth ([COSTS.md](../COSTS.md)); [COSTS.md](../COSTS.md#the-seeded-launch-corpus) says how `LIBRARY_CAP` compares with what the maximum holds.

Use the direct host that Cloud injects as `DATABASE_URL`, not the `-pooler` host: the pooler is PgBouncer in transaction mode and would need `statement_cache_capacity=0` on every connection. Cloud's TLS certificate is public (Let's Encrypt), so `sslmode=require` works as is.

**Connections.** Each process opens a pool lazily, up to `DB_MAX_CONNECTIONS` (default 10) connections, shared by everything in the process; the worker's `--concurrency` does not add pools. Starter's one App replica runs the server, two workers and the scheduler: 4 pools, at most 4 × 10 = 40 connections. Growth: N web replicas, one `indexing` worker, one scheduler and one `ondemand` worker, at most (N + 3) × 10; at 10 replicas, 130. Cloud's per-CU connection limit is **unverified** (the docs did not state it; Neon's own documentation puts it in the low hundreds for the smallest sizes). If a limit is hit, set `DB_MAX_CONNECTIONS=5` on the workers first: they hold connections mostly idle. A database that is scaled to zero wakes on a connection, and any open connection keeps it awake, which the queue workers' polling does always: bill for the minimum CU all month.

**Backups.** Point-in-time restore (7 days) is the primary backup; a daily encrypted dump in a bucket outside Cloud is the second, for losing the account itself. [RESTORE-DRILL.md](RESTORE-DRILL.md) has the restore procedure, the sizes and the retention that fits a free bucket tier. The dump is off since 2026-12-26 ([RUNBOOK.md](RUNBOOK.md#operating-on-laravel-cloud), "Back up"). To turn it on, set `BACKUP_S3_ENDPOINT`, `BACKUP_S3_BUCKET` and the three secrets in `deploy/cloud.env.example`; the scheduler runs `backup:run` at 03:15 UTC on the one cluster that holds it (Growth's `indexing` cluster; Starter's App cluster), which needs disk for the encrypted dump (2 GB of memory holds about 60 libraries; see the doc). It uses `pg_dump`, `gpg` and `curl` from Cloud's image: check `pg_dump --version` (18) and `gpg --version` in the Commands tab, and run `context9-server backup:run` there once.

## Edge network

Cloud puts Cloudflare in front of every app. Settings, under the environment's Network:
- **Path blocking: on** (it answers requests for `/.env`, `/.git/config`, `*.php` and the like before they reach the app).
- **HSTS: on**, once the custom domain works (it is off by default).
- **Markdown for Agents: off.** The edge would otherwise rewrite our HTML pages for agents that ask.
- **Basic edge rate limiting** (Growth, 100 requests a minute per IP): **off**. A keyed agent may make 600 requests a minute, and the edge would challenge it first; the app limits every caller itself. **Under Attack Mode** is the lever for an emergency.
- The edge honours `Cache-Control`. Answers carry `private, max-age=300`, so no shared cache keeps one (a takedown must take effect at once); web pages carry `Set-Cookie`, which also stops caching. A path ending in `.js` (a library page such as `/libraries/vercel/next.js`) counts as an asset by extension, but its response still has the headers above.

## Client IP (C1)

Every limit, quota and rate-limit key uses the caller's network (IPv4 `/32`, IPv6 `/48`), so the app must see the right address. Leave `TRUSTED_PROXIES` **unset**. When `LARAVEL_CLOUD` is true, laravel-rust 0.5 then trusts the proxy that calls the app, and the client is the rightmost `X-Forwarded-For` entry that is not the peer's own address; entries to its left, which a caller can forge, are ignored. `config:check` accepts the empty list on Cloud (and refuses it elsewhere when on-demand is enabled, and refuses `*` everywhere).

**Unverified until a real deploy:** the exact `X-Forwarded-For` shape that reaches the app (whether the Cloudflare hop and Cloud's own proxy hop both append, so the rightmost entry might be Cloud's proxy or Cloudflare's edge rather than the caller). The go-live check: from two different networks (home Wi-Fi and a phone hotspot), call `/api/v2/libs/search?libraryName=react` and compare `X-RateLimit-Remaining`: the counters must be independent, and a forged `X-Forwarded-For: 9.9.9.9` must change nothing.

If they are shared (every caller seems to be one address), set `TRUSTED_PROXIES` to an explicit list as a variable: loopback, the private ranges and Cloudflare's published ranges but `2a06:98c0::/29`, which Cloudflare Workers' requests come from (a trusted Worker could name any caller's address; over IPv4 a Worker shares Cloudflare's ranges, so run the check below again with the list set). The line is in `deploy/cloud.env.example`, and `config:check` accepts it (`the_cloudflare_fallback_list_is_accepted`). Cloudflare's ranges change rarely (<https://www.cloudflare.com/ips/>); check them at each deploy.

## Disk and timeouts

An instance has 512 MB of disk for each 1 GB of memory, and the disk is per replica and ephemeral. A clone for indexing may use `INGEST_MAX_CLONE_BYTES` = 200 MB (the cap on what it transfers and writes), and the checkout is removed when the run ends. A worker process with `--concurrency=2` holds two runs at once, so:

| Process | Largest clones at once | Disk needed (clones only) |
| --- | --- | --- |
| `indexing` worker, concurrency 2 | 2 × 200 MB | 400 MB |
| `ondemand` worker, concurrency 1 | 1 × 200 MB | 200 MB |
| Starter's App cluster, both workers | 3 × 200 MB | 600 MB |

Cloud does not say whether the disk also holds the application (`/workspace` and the binary); assume it does and leave 300 MB for it and for `TMPDIR`. That gives: the `indexing` worker needs at least **2 GB** of memory (1 GB of disk); the `ondemand` worker **1 GB** (512 MB of disk: 200 MB of clone plus 300 MB; **tight**, so 2 GB if a run fails with "no space left"); Starter's single App cluster **2 GB** at the very least (1 GB of disk against 600 MB of clones plus 300 MB). The processes themselves are small: in the rehearsal the web server held 17 MB, a worker 11 MB, the scheduler 9 MB ([REHEARSAL.md](../m5/REHEARSAL.md)), so the disk, not memory, sets these sizes. The backup dump also lands in `TMPDIR` (see Backups).

The HTTP timeout is 20 seconds by default (5 to 60), and then the caller gets a 504. The slowest bounded request path: a query waits at most `EMBEDDINGS_QUERY_TIMEOUT_SECONDS` = 5 for its embedding, then answers from full text; an on-demand lookup of a name nobody added resolves the registry for at most `ONDEMAND_RESOLVE_SECONDS` = 6 and then asks GitHub once, within the same bound, before it queues the index run (the run itself is a background job). The worst chain is a lookup (6 s) followed by the query's embedding (5 s) and the database: under 15 seconds. **Keep the default 20 seconds.** A longer timeout would only let a stuck request hold a connection.

## Logs

`LOG_CHANNEL` is set by Cloud to its socket channel, which writes JSON lines; context9's access line (one per request: method, route, status, milliseconds, a hashed network and a request id, and nothing a caller typed) arrives there. Cloud keeps logs for 1 day on Starter and 7 days on Growth. Search by the `request_id` in an alert or an error report. Cloud's load balancer sets `Cloud-Request-ID`; whether it replaces one a caller sent is unverified until a real deploy (GO-LIVE probe).

## What is unverified until a real deploy

- The exact `X-Forwarded-For` shape at the app (Client IP, above): the two-network check settles it.
- Whether Cloud's edge replaces a `Cloud-Request-ID` a caller sent (the probe in GO-LIVE).
- Cloud's builder CPU and memory, and whether its cache survives a build that times out (BUILD.md, once written).
- The per-CU connection limit of Serverless Postgres, and the price of point-in-time history storage.
- Exact versions of `git`, `pg_dump` and `gpg` in Cloud's runtime image: run `git --version` and `pg_dump --version` in the Commands tab. The tools the dump needs are listed in the image docs, not versioned.
- Whether the disk figure includes the application.
- Whether a web replica's autoscaling counts our requests the way the docs' figure for Laravel Rust (373 in-flight requests a vCPU) says.
- Sentry at runtime: the release image has the feature off.
- The four pages `/submit`, `/report`, `/admin/queue` and `/admin/status` have never been opened in a browser: open each once as the operator.

## Self-host instead

To run the same server on a machine of your own behind Caddy, see [`deploy/compose.prod.yaml`](../../deploy/compose.prod.yaml), `deploy/.env.production.example` and `deploy/gen-secrets.sh` (build the `context9:selfhost` image first), and the QUICKSTART "Hosting" section. The profile embeds with Ollama's `nomic-embed-text` at 768 dimensions; OpenRouter is a documented override.
