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

A caller's own `X-Request-Id`, when it is 1 to 128 letters, digits and `-_.:`, is kept as the request's id, and a `Cloud-Request-ID` header is logged as sent. Behind a proxy of your own, have it drop both from incoming requests.
