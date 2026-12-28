# context9 runbook

This runbook is for running context9 on Laravel Cloud ([LARAVEL-CLOUD.md](LARAVEL-CLOUD.md)), written from the rehearsal in Cloud-like containers ([REHEARSAL.md](../m5/REHEARSAL.md)): what is here as a command was run there. Where Cloud's own console is the tool (the deploy button, a database restore), the rehearsal could only stand in for what it does, and the text says so. A short self-host section ends the file. The owner's one-off steps are elsewhere: [LAUNCH.md](LAUNCH.md) (deploying and seeding milestone 6), [LAUNCH-M7.md](LAUNCH-M7.md) (milestone 7: pruning, re-indexing, resuming the seed) and [GO-PUBLIC.md](GO-PUBLIC.md) (opening the repository).

## Operating on Laravel Cloud

**Deploy.** Push to the connected branch (or press Deploy). Cloud builds with `node -v && npm ci --audit false`, `npm run build`, `cargo build --release` (2 to 4 minutes cold, [BUILD.md](BUILD.md)), runs the deploy command `context9-server migrate --force` once, and only then moves traffic to the new version; a failing migration cancels the rollout and leaves the old version serving (a failed migration exits non-zero: `scripts/check-deploy-step.sh`). The rehearsal's deploy step ran it against the eval database as it was before this milestone and applied 7 migrations; a second run answers `No pending migrations found.` Then check `/up`, `/ready` (`ready: true`) and the status page, and in the Commands tab `context9-server config:check`, which prints nothing wrong with the environment, or what is.

**Roll back.** Redeploy an earlier commit from Cloud's Deployments page. Migrations only go forward, so a rollback changes the code and never the schema: it works while the older code runs on the newer schema, which holds for a migration that only adds. Every migration of this milestone adds (a table, a column, a trigger); read `database/migrations` for the ones since the commit you return to before you rely on it, and expect to restore from a backup (below) for one that does not. Not rehearsed: the rehearsal has one build. Before rolling back past the release that added versioned doc folders, set `INGEST_VERSIONED_FOLDERS=false` (so no run adds them again) and run `DELETE FROM library_versions WHERE source = 'folder';` on the database (their documents and snippets go with them): the older build does not know that value.

**Back up.** Cloud's 7 days of point-in-time history is **the only backup**: the owner chose to stay on Starter, where a dump of the seeded database does not fit on the disk ([COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit)). Losing the Cloud account, or finding damage after 7 days, loses what people added (API keys, reports, submissions); the libraries can be seeded again.

The daily dump outside Cloud is off while `BACKUP_S3_ENDPOINT` is unset: that variable is the only switch. `backup:run` is still scheduled at 03:15 UTC, but it exits 0, starts nothing and raises no alert. To bring it back:

1. Give the dump a disk that holds it (COSTS.md lists the instances), or run `deploy/backup.sh` on a machine of your own.
2. Set `BACKUP_S3_ENDPOINT` again, check that the bucket, key and `BACKUP_GPG_PUBLIC_KEY` variables of `deploy/cloud.env.example` are set, and redeploy. `config:check` names any that is missing.
3. Run `context9-server backup:run` once from the Commands tab, then the restore drill ([RESTORE-DRILL.md](RESTORE-DRILL.md#the-restore-drill)).

A run by hand, here in the rehearsal:

```
$ context9-server backup:run
backup: context9-20261225T115724Z.dump.gpg, 52727206 bytes, 5 s
```

It exits non-zero and raises `backup_failed` when it fails ([RESTORE-DRILL.md](RESTORE-DRILL.md) has the keys, the retention and the sizes).

**Restore from point-in-time history** (a bad migration, deleted rows): [RESTORE-DRILL.md](RESTORE-DRILL.md), "Cloud point-in-time restore": restore to a new cluster before the damage, attach it, redeploy.

**Restore from the dump outside Cloud** (the account is lost): on a machine with docker, gpg and curl, `deploy/restore-drill.sh <object-or-file> <private-key-file>` restores into a throwaway Postgres and proves it serves; the rehearsal restored its 52.7 MB dump in 7 seconds (13 libraries, 22 versions, 12,698 snippets, one `query-docs` answered). For a real recovery, `pg_restore --no-owner` it into a Postgres 17 with pgvector, point `DATABASE_URL` at it, run `context9-server migrate --force`, and start the server and workers.

**Rotate a secret.** Set the new value (Secrets Manager or the environment), redeploy (Cloud restarts every process), then revoke the old one at its source. Rehearsed:
- `INGEST_ADMIN_TOKEN` (and `INGEST_WEBHOOK_SECRET`): after the redeploy the old token answers `401` and the new one is accepted.
- `APP_KEY`: signs everyone out and nothing else. The old session cookie still gets `200` and a new session; API keys are stored as SHA-256 hashes and do not depend on it; encrypted session rows from before are unreadable and expire on their own. Cloud generates the key for the environment: rotate it only through Cloud, and never put a local key in.
- `EMBEDDINGS_API_KEY`: make the new OpenRouter key (with its credit limit) first, set it, redeploy, then delete the old key. Queries embedded during the swap fall back to full text, never to an error.
- `GITHUB_TOKEN`, `GITHUB_CLIENT_SECRET`, `ALERT_WEBHOOK_URL`, the bucket's keys: the same order. A GitHub OAuth secret change signs nobody out.

### Seeding

The owner runs this against production; it was not run while it was built (only in `tests/seed_command.rs`, with GitHub faked and runs left queued). Both queue workers must be up and `GITHUB_TOKEN` set. In the Commands tab, first:

```
context9-server library:seed --dry-run
```

It asks GitHub about every entry it would add and changes nothing. **Before you seed:** the off-platform backup does not work on Starter at this size, and point-in-time restore is the only backup ([COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit)). Then seed in batches, each ending by itself inside the Commands tab's 30 minutes, with a stop at 90 % of 1 CU's 4 GiB:

```
context9-server library:seed --max-minutes 25 --max-db-bytes 3865470566
```

Run it again while it ends with `stopped at the time limit`; stop at `stopped at the size limit` or `stopped at the cap`. A batch that retries failed runs needs `--retry-failed` on every rerun too: a time or size stop that leaves retries says how many. Between batches read the database's size (`psql` with `DATABASE_URL`, from the Commands tab or your machine; or the database's page in Cloud), `/api/v2/context` p95 (`scripts/latency-probe.sh`) and the OpenRouter balance:

```
psql "$DATABASE_URL" -c "SELECT pg_database_size(current_database()) AS bytes, (SELECT count(*) FROM snippets) AS snippets"
```

`library:seed` adds the entries of `seed/libraries.json` (built into the server, so a changed list needs a deploy) in list order as operator libraries and queues their runs, waiting while `SEED_MAX_INFLIGHT` (2) of the list's libraries are queued or indexing, and stops with `stopped at the cap: N added, M waiting` at `LIBRARY_CAP` less `SEED_RESERVE` (40), which counts every library held but the disallowed, the moved and those whose first run failed. The whole list takes hours, and Cloud's Commands tab stops a command after 30 minutes, so each run stops adding after `SEED_MAX_MINUTES` (25, `--max-minutes`, 0 for none), waits at most 3 more for the runs in flight and prints `stopped at the time limit: N added, M waiting; run it again to go on`. Run it again until it no longer does. With `SEED_MAX_DB_BYTES` (`--max-db-bytes`, off by default) it adds nothing to a database of that size and prints `stopped at the size limit`; runs already queued still finish and grow it: up to `SEED_MAX_INFLIGHT` libraries of `INGEST_MAX_LIBRARY_SNIPPETS` snippets each (at 7,350 bytes a snippet about 1.47 GB at the defaults), more where other runs are queued. Set it that far below what must not be passed, or lower the worst case with `--max-inflight 1` (about 0.74 GB). While it waits it prints `waiting for N runs (M min)`, at once and then every minute; if `N` does not fall, check the `indexing` worker. Stopping it, or losing the command, is safe: run it again and it goes on where the database says it was. Before you do, check that no other seeder is still running (the Commands tab's history): nothing stops two, and together they queue more than the limit and can pass the cap. `--limit N` adds N and returns.

`failed: …` names why an entry was not added (not found, private, archived, a licence not indexed); those are not stored, and are asked about again next time. `deferred: …` is a GitHub call that failed (a rate limit, a 5xx): run again later. A run that ended in an error is listed with it and queued again only with `--retry-failed`, when a place is free (else `not retried, no place free`). A taken-down or disallowed repository is skipped. Then:

```
context9-server library:seed --report
```

gives one line per entry (`served`, `indexing`, `queued`, `failed`, `waiting`, `withdrawn`) from the database alone, then the failed runs and the thin libraries (fewer than 10 snippets, or only the README and examples). A `waiting` entry is not a library yet: why an entry was not added (not found, licence) is not stored, so it shows as `waiting` too, and `--dry-run` says why.

**Handle a takedown.** [TAKEDOWN.md](../TAKEDOWN.md) is what the owner is told. As an operator, signed in with GitHub, find the library in `/admin/queue` or its page and use "Take down", with the reason and who asked. It withdraws the library at once (its documents are deleted, its versions answer the takedown reason) and records its ID and repository URL so no lookup, submission or run adds it again. In the rehearsal, with a cached answer for a library, the next request after the takedown was a `404`, not the cached answer, and answers carry `Cache-Control: private, max-age=300`, which no shared cache keeps (the rehearsal applied the takedown's rows by SQL, as its page needs a GitHub session: the route itself is tested in `tests/moderation.rs`). Reports from `POST /api/v2/reports` wait in the same queue.

**Lift an on-demand library's caps.** A served on-demand library whose runs fail with `over the limit of …` (`ONDEMAND_MAX_*`) is taken over with `context9-server library:adopt /owner/name` in the Commands tab: it becomes the operator's, under the `INGEST_MAX_*` caps, and a run of its default version is queued (`--sync` runs it in the command instead). Its other versions use those caps from their next run. It refuses a disallowed or taken-down library and one whose licence context9 does not index; a library withdrawn by a cap on its first run is disallowed, so it needs `library:remove` and then `library:add`.

**Read the status page.** `/admin/status` (operators only) is the first stop: queue depth by queue, the oldest waiting job, runs queued, indexing, failed and overdue, the failed runs of the last 24 hours with their reasons, GitHub's calls left this hour, whether queries are being answered from full text, submissions waiting for review, and the `/ready` checks that are not ok. [Metrics and alerts](#metrics-and-alerts) says what each means. Cloud's own pages cover CPU, memory and logs (1 day kept on Starter, 7 on Growth).

**Alerts.** `ALERT_WEBHOOK_URL` is optional: without it there is no push notification, while `/admin/status`, the printed rules of `alerts:check` and [alerts.yml](alerts.yml) remain. Each rule `alerts:check` posts to it, and `backup_failed`, is in the table under [Metrics and alerts](#metrics-and-alerts), with what to look at.

## Monthly: edit funding/ledger.json

`/funding` shows `funding/ledger.json`, compiled into the binary: an edit is a commit and a deploy. Each month set `updated` (`YYYY-MM`), each `monthlyCost` line from the bills (Laravel Cloud, Postgres, OpenRouter, R2) with its `basis`, and `receivedMonthlyUsd`. Change `libraryCap` and `capOptions` when the cap or the prices in [COSTS.md](../COSTS.md) change. If the total changes, change the monthly plan's `amount` in `funding.json` to match (`cargo test --test funding` checks it).

`/sponsors` shows `funding/sponsors.json` the same way. An entry is `{"name", "tier", "url", "logo"}`: `tier` is the monthly dollars (listed from 25, `logo` from 100, `url` from 500), `url` is `https`, and `logo` is `/sponsors/<file>` for a file committed in `public/sponsors/`. `url` and `logo` may be left out.

## Health

| Route | For | Answers |
| --- | --- | --- |
| `GET /up` | Liveness: Laravel Cloud's startup and readiness checks, and the self-host compose healthcheck of the server (Task 20). | `200` once the process has booted. It is answered before any middleware and checks nothing else, so a database blip never takes Cloud's instances out of service. Keep Cloud's checks on it. |
| `GET /ready` | Readiness: uptime monitors, and the self-host Caddy `health_uri` (Task 20). | `200` while the server can answer, perhaps degraded; `503` while the database, its migrations or the queue's table fail. |

```json
{"ready":true,"checks":{"database":"ok","embedder":"degraded","github_token":"off","migrations":"ok","queue":"ok"},"degraded":["embedder"],"failing":[]}
```

| Check | `ok` when | Otherwise |
| --- | --- | --- |
| `database` | `SELECT 1` answers within 1 second. | `failing`; `migrations` and `queue` then read `unknown`. |
| `migrations` | Every migration built into the binary has run. | `failing`: run `context9-server migrate --force`. |
| `queue` | The `jobs` table answers within 1 second. | `failing`. |
| `embedder` | A query embedding of one word comes back within 2 seconds. | `degraded`, never `failing`: queries answer from full text alone, with `X-Context9-Degraded: lexical`. |
| `github_token` | `GITHUB_TOKEN` is set while `ONDEMAND_ENABLED` is true; `off` while it is false. | `degraded`: on-demand lookups get GitHub's 60 anonymous calls an hour, and reads are untouched. A production start refuses this anyway. |

Each process keeps the database outcomes for 1 second and the embedder's for 15, and runs one check of each at a time, to its end even when the caller hangs up. However often `/ready` is asked, it costs at most 3 queries a second and one embedding every 15 seconds, which OpenRouter bills. No embedding is made while queries are shed or every embedding permit is taken: the embedder then reads `degraded`. A probe holds one of the `SHED_EMBED_PERMITS` for up to 2 seconds in each 15, so a query arriving then may answer from full text, and it counts in `QUERY_EMBEDS` and the shed's p95 ring like a query's embedding: a failed probe is a failed query embedding. So `/ready` can lag a recovery by up to 15 seconds. It is not throttled, turned away or cached (`Cache-Control: no-store`), starts no session, and its body holds check names and outcomes only: no host, URL, key or error text. A failing check writes a `warning` line: the database's error, or for the embedder the error's type and the provider's HTTP status only. Each call writes an access line, like any request.

## Logs

Where they go, and for how long:

- **Laravel Cloud.** Cloud sets `LOG_CHANNEL=laravel-cloud-socket`, which sends every line to the environment's Logs page as JSON, whatever `LOG_FORMAT` says. Cloud keeps them 1 day on Starter and 7 days on Growth.
- **Self-host.** Lines go to standard error as one JSON object each: `LOG_FORMAT=json` is the default when `APP_ENV=production`. Docker keeps them: `deploy/compose.prod.yaml` (Task 20) sets the `json-file` driver with `max-size: 20m` and `max-file: 5`, at most 100 MB per container.

`LOG_LEVEL=info` is the default. Each request writes one `access` line at `info` once its response is ready:

```json
{"time":"2026-12-25T05:40:31.566202Z","level":"info","message":"request","target":"access","request":{"id":"8e3889d25e7ade6546952b80187c1c07","method":"GET","path":"/libraries/acme/demo","route":"/libraries/{*slug}"},"fields":{"status":200,"duration_ms":29.775,"key":false,"cache":"none","degraded":false,"client":"f6c0335d62427f7f"}}
```

| Field | What it says |
| --- | --- |
| `request.id` | The `X-Request-Id` the response carries: search for it when a caller reports a failure. On Cloud, `request.cloud_request_id` is Cloud's own. |
| `request.route`, `request.path` | The route's template, and the path without its query string. |
| `status`, `duration_ms` | The response's status, and the time until it was ready. |
| `key` | Whether an API key authenticated the request. |
| `cache` | `hit` or `miss` as the response cache answered `/api/v2/context`, `/api/v2/libs/search` or `query-docs`; `none` for a request that asked it nothing. |
| `degraded` | Whether the answer was made from full text alone, under load (`X-Context9-Degraded: lexical`). |
| `client` | The first 16 hex digits of the HMAC-SHA256, under `APP_KEY`, of the caller's network (an IPv4 address, an IPv6 /48): one network's lines share it, and no line names the network. A new `APP_KEY` changes every value. |

No line holds a query string, a body, an `Authorization` header, a cookie, an API key or a client address. A server error or a panic also writes an `error` line with the target `laravel::errors`, the request's id, and the error's type and location. `/up` is answered before any middleware, so Cloud's health checks write no line, and a request whose caller leaves before the response is ready writes none either: the framework's own `laravel::request` line records it as a `499`, at `debug` outside local development (`LOG_LEVEL=info,laravel::request=debug` turns it on). With `APP_ENV=local`, that framework line is at `info`, so each request shows twice.

A caller's own `X-Request-Id`, when it is 1 to 128 letters, digits and `-_.:`, is kept as the request's id, and a `Cloud-Request-ID` header is logged as sent. Cloud's load balancer sets `Cloud-Request-ID`; whether it replaces a value a caller sent is unverified until a real deploy (the probe in GO-LIVE). Behind a proxy of your own, have it drop both from incoming requests; the self-host Caddyfile does.

## Metrics and alerts

Three things tell the operator how the server is doing: the status page, a Prometheus endpoint, and alerts posted to a webhook.

**`GET /admin/status`**, signed in as an operator, shows the queues (jobs waiting, the oldest one ready to run, submissions waiting for review), the runs (queued, indexing, failed, overdue by 15 minutes, and the libraries the daily trust recompute could not score), GitHub's calls left this hour, whether queries are answered from full text alone and for how long, the readiness checks, and the runs failed in the last 24 hours by library ID and version.

**`Server-Timing`** on `GET /api/v2/context` answers where one slow request went, without `/metrics`: `total` and the phases above that ran, in milliseconds (`total;dur=412.0, cache;dur=3.1, embed;dur=350.2, sql;dur=55.4, rank;dur=2.8`). A cached answer has `total` and `cache` only. Errors carry no header.

**`GET /metrics`** answers `404` while `METRICS_TOKEN` is unset: leave it unset on Laravel Cloud, which has metrics of its own and no proxy in front that could keep `/metrics` private. Set, it needs `Authorization: Bearer <METRICS_TOKEN>` (`401` otherwise) and answers Prometheus' text format, `no-store`. It is outside the web and API groups, so it starts no session and is answered while the in-flight gate turns callers away. Its labels are route templates and fixed words only: no library ID, query, key or address.

| Metric | Type | What it counts |
| --- | --- | --- |
| `context9_http_requests_total{route,class,status}` | counter | Requests answered, by route template, `anonymous` or `keyed`, and `2xx`…`5xx`. |
| `context9_cache_total{result}` | counter | Response cache lookups, `hit` or `miss`. |
| `context9_shed_total{mode}` | counter | Queries answered with their vector (`normal`), and from full text alone, as they were shed or their embedding failed (`lexical`). |
| `context9_embed_seconds{kind}` | histogram | Embedding calls' wall time, `query` or `document`, in buckets from 25 ms to 120 s. `/ready`'s probes count as queries. |
| `context9_embed_failures_total{kind}` | counter | Embedding calls that failed. |
| `context9_context_phase_seconds{phase}` | histogram | Time context requests (REST and MCP) spent in each phase they ran, in buckets from 10 ms to 10 s: `cache` (picking the served version, reading and keeping the cached answer, counting the query), `embed` (the query embedding), `sql` (the ranking query and its retry after a timeout), `rank` (ordering, packing and rendering). |
| `context9_db_up` | gauge | `1` when the database answered this scrape's queries within 2 seconds; the gauges below are only there then. |
| `context9_queue_depth{queue}` | gauge | Jobs waiting on `indexing`, `ondemand` and `default`. |
| `context9_oldest_queued_seconds` | gauge | How long the oldest job ready to run has waited. |
| `context9_runs{state}` | gauge | Library versions `queued`, `indexing` or in `error`. |
| `context9_runs_failed_24h` | gauge | Runs failed in the last 24 hours, but an on-demand library's first, which its next lookup tries again. |
| `context9_runs_overdue` | gauge | Workflow runs whose wake-up, or whose worker's lease, is over 15 minutes past, and running ones that never took a lease, which `workflow:recover` also wakes (accepted risk R6). |
| `context9_github_rate_remaining` | gauge | GitHub's calls left this hour for `GITHUB_TOKEN`, as GitHub last said; absent once its `x-ratelimit-reset` has passed, or when it has not answered this hour. |
| `context9_pending_reviews` | gauge | Submissions waiting for an operator. |
| `context9_libraries` | gauge | Libraries held, every one but those disallowed or moved: what `LIBRARY_CAP` counts. |
| `context9_query_embed_tokens_today` | gauge | Tokens query embeddings have spent today (UTC), over every server. |
| `context9_query_embed_token_budget` | gauge | `QUERY_EMBED_TOKENS_PER_DAY`; `0` is no budget. |
| `context9_trust_failures` | gauge | Libraries the last daily trust recompute could not score. |

Counters are each process's since it started: a scrape reaches one server, and each replica keeps its own.

**`alerts:check`** runs every 5 minutes from the scheduler, on one server (Laravel Cloud's scheduler toggle, or the self-host compose `scheduler`). Each rule that holds is printed, and posted to `ALERT_WEBHOOK_URL` unless it was posted in the last 6 hours (the framework cache keeps that); a failed post is tried again at the next run, and the command then exits 1. Unset, nothing is posted. A post is JSON with the rule's name and a fixed sentence, as `text` (Slack) and `content` (Discord), which ntfy shows whole; it never names a library, a host or a secret, so look at `/admin/status` for the rest. Each post waits at most 5 seconds.

| Rule | Holds when |
| --- | --- |
| `queued_run_old` | The oldest job ready to run has waited over 30 minutes. |
| `queue_deep` | A queue holds more than `ALERT_QUEUE_DEPTH` (50) jobs. |
| `run_failed` | A run failed in the last 24 hours, but an on-demand library's first. |
| `runs_overdue` | A workflow run has been overdue for over 15 minutes, or is running without a lease. |
| `github_rate_low` | GitHub said fewer than 200 calls are left this hour. |
| `queries_lexical` | For over 10 minutes, on any server, at least one query every 2 minutes was answered from full text alone. Any such answer counts, a query shed only because both embedding permits were busy too, so a steady trickle of busy moments raises it as a slow or failing embedder does. |
| `ready_degraded` | A `/ready` check but the embedder's is degraded or failing: a pending migration, the queue's table, or on-demand on without `GITHUB_TOKEN`. |
| `query_budget_low` | Over 80 % of the day's `QUERY_EMBED_TOKENS_PER_DAY` is spent. Past it queries answer from full text until midnight UTC (`queries_lexical` then fires too); index runs still embed. Find who is spending it in the access log (`client`, `key`) before raising it, and check the OpenRouter balance. |
| `backup_failed` | `backup:run` failed or ran past `BACKUP_TIMEOUT_SECONDS`, so there is no new off-platform copy. Read the `the off-platform backup failed` error line in the logs (its output is scrubbed of secrets): a full disk, a changed bucket key or an unreachable endpoint are the usual causes. Point-in-time restore is unaffected ([RESTORE-DRILL.md](RESTORE-DRILL.md)). |

The scheduler's process has neither the server's queries nor its `/ready` probe, so what only a process knows reaches it through the cache: each server renews `shed:lexical_since` at most once a minute while its queries go lexical, which is how `queries_lexical` sees the embedder, and GitHub's last rate headers and the trust recompute's count are kept there too. `docs/ops/alerts.yml` holds the same rules, but `ready_degraded`, for a Prometheus of the operator's; probe `/ready` for that one.

A database outage raises no webhook alert: `alerts:check` reads its figures from the database, and the scheduler keeps its `on_one_runner` and overlap locks in the database cache, so the check fails before it posts anything (and its error goes to the logs). Point an uptime monitor at `/ready`, which answers `503` naming `database` then, and let it page you; on Laravel Cloud, whose own checks use `/up`, that monitor is the only alert for it.

**Sentry** is not in the release image. A build with `cargo build --release --features sentry` and a `SENTRY_DSN` sends each `error` line (server errors, panics) to Sentry, without the request (body, headers, cookies, query string) or personal data; without the DSN nothing starts.

## Self-host

On the one machine of `deploy/compose.prod.yaml` (project `context9-selfhost`; QUICKSTART, "Hosting"): `docker compose -p context9-selfhost -f deploy/compose.prod.yaml --env-file deploy/.env.production ps` shows it, `logs -f server` follows the server, and a deploy is `build` then `up -d`: the one-shot `migrate` service runs `migrate --force` before the server starts. `backup:run` runs from the compose `scheduler` and needs the `BACKUP_*` settings in `deploy/.env.production`; the restore drill and point-in-time history do not apply the same way: the dump is the only backup. Caddy keeps its certificates in the `caddy-data` volume (back it up, or it asks Let's Encrypt again). A secret is rotated by editing `deploy/.env.production` and `up -d`.

**Upgrading** a stack created on the old `172.30.0.0/24` network: the next `up -d` recreates the network as `172.28.0.0/24` and restarts the whole stack; the volumes are kept.
