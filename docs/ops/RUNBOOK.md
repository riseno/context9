# context9 runbook

TODO(task 23): the rest of this runbook is written from the rehearsal run, for Laravel Cloud operations, with a short self-host section.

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

**`GET /metrics`** answers `404` while `METRICS_TOKEN` is unset: leave it unset on Laravel Cloud, which has metrics of its own and no proxy in front that could keep `/metrics` private. Set, it needs `Authorization: Bearer <METRICS_TOKEN>` (`401` otherwise) and answers Prometheus' text format, `no-store`. It is outside the web and API groups, so it starts no session and is answered while the in-flight gate turns callers away. Its labels are route templates and fixed words only: no library ID, query, key or address.

| Metric | Type | What it counts |
| --- | --- | --- |
| `context9_http_requests_total{route,class,status}` | counter | Requests answered, by route template, `anonymous` or `keyed`, and `2xx`…`5xx`. |
| `context9_cache_total{result}` | counter | Response cache lookups, `hit` or `miss`. |
| `context9_shed_total{mode}` | counter | Queries answered with their vector (`normal`), and from full text alone, as they were shed or their embedding failed (`lexical`). |
| `context9_embed_seconds{kind}` | histogram | Embedding calls' wall time, `query` or `document`, in buckets from 25 ms to 120 s. `/ready`'s probes count as queries. |
| `context9_embed_failures_total{kind}` | counter | Embedding calls that failed. |
| `context9_db_up` | gauge | `1` when the database answered this scrape's queries within 2 seconds; the gauges below are only there then. |
| `context9_queue_depth{queue}` | gauge | Jobs waiting on `indexing`, `ondemand` and `default`. |
| `context9_oldest_queued_seconds` | gauge | How long the oldest job ready to run has waited. |
| `context9_runs{state}` | gauge | Library versions `queued`, `indexing` or in `error`. |
| `context9_runs_failed_24h` | gauge | Runs failed in the last 24 hours, but an on-demand library's first, which its next lookup tries again. |
| `context9_runs_overdue` | gauge | Workflow runs whose wake-up, or whose worker's lease, is over 15 minutes past, and running ones that never took a lease, which `workflow:recover` also wakes (accepted risk R6). |
| `context9_github_rate_remaining` | gauge | GitHub's calls left this hour for `GITHUB_TOKEN`, as GitHub last said; absent once its `x-ratelimit-reset` has passed, or when it has not answered this hour. |
| `context9_pending_reviews` | gauge | Submissions waiting for an operator. |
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
| `backup_failed` | `backup:run` failed or ran past `BACKUP_TIMEOUT_SECONDS`, so there is no new off-platform copy. Read the `the off-platform backup failed` error line in the logs (its output is scrubbed of secrets): a full disk, a changed bucket key or an unreachable endpoint are the usual causes. Point-in-time restore is unaffected ([RESTORE-DRILL.md](RESTORE-DRILL.md)). |

The scheduler's process has neither the server's queries nor its `/ready` probe, so what only a process knows reaches it through the cache: each server renews `shed:lexical_since` at most once a minute while its queries go lexical, which is how `queries_lexical` sees the embedder, and GitHub's last rate headers and the trust recompute's count are kept there too. `docs/ops/alerts.yml` holds the same rules, but `ready_degraded`, for a Prometheus of the operator's; probe `/ready` for that one.

A database outage raises no webhook alert: `alerts:check` reads its figures from the database, and the scheduler keeps its `on_one_runner` and overlap locks in the database cache, so the check fails before it posts anything (and its error goes to the logs). Point an uptime monitor at `/ready`, which answers `503` naming `database` then, and let it page you; on Laravel Cloud, whose own checks use `/up`, that monitor is the only alert for it.

**Sentry** is not in the release image. A build with `cargo build --release --features sentry` and a `SENTRY_DSN` sends each `error` line (server errors, panics) to Sentry, without the request (body, headers, cookies, query string) or personal data; without the DSN nothing starts.
