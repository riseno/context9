# context9 runbook

TODO(task 23): the rest of this runbook is written from the rehearsal run, for Laravel Cloud operations, with a short self-host section.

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

No line holds a query string, a body, an `Authorization` header, a cookie, an API key or a client address. A server error or a panic also writes an `error` line with the target `laravel::errors`, the request's id, and the error's type and location. `/up` is answered before any middleware, so health checks write no line, and a request whose caller leaves before the response is ready writes none either: the framework's own `laravel::request` line records it as a `499`, at `debug` outside local development (`LOG_LEVEL=info,laravel::request=debug` turns it on). With `APP_ENV=local`, that framework line is at `info`, so each request shows twice.

A caller's own `X-Request-Id`, when it is 1 to 128 letters, digits and `-_.:`, is kept as the request's id, and a `Cloud-Request-ID` header is logged as sent. Behind a proxy of your own, have it drop both from incoming requests.
