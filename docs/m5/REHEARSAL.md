# The Cloud-like rehearsal

**Result: 14 of 14 hostile-traffic checks pass, and nothing blocks the deploy that the rehearsal can see.** Two things it cannot settle are listed under [What the rehearsal cannot show](#what-the-rehearsal-cannot-show); `docs/ops/GO-LIVE.md` has the checks that settle them on the real deployment.

The stack is `deploy/rehearsal/compose.yaml`, project `context9-m5-rehearsal`, driven by `deploy/rehearse.sh` and attacked by `deploy/hostile.sh`. Its data lives in `/tmp/context9-m5-rehearsal/`. Nothing in it leaves the Mac: the app has no route out, no real OAuth app, GitHub token, OpenRouter key or bucket exists, and the demo stack and the eval stack were not touched.

## How it mimics Laravel Cloud

| Cloud | The rehearsal |
| --- | --- |
| Cloudflare, then Cloud's proxy, then the app on `PORT` | `edge`: nginx, the only service with a published port (`127.0.0.1:8443`, a self-signed certificate for `context9.localtest.me`). It appends the connecting address to any incoming `X-Forwarded-For` (`$proxy_add_x_forwarded_for`, so a forged entry stays on the left), sets `X-Forwarded-Proto: https`, `X-Forwarded-Host` and a `Cloud-Request-ID`, limits no body below Cloud's 500 MB, times out at Cloud's 20 seconds, and streams request bodies. nginx rather than Caddy because it makes the appended chain explicit |
| The Rust runtime image | `context9:m5-cloudlike` (`deploy/rehearsal/cloud-runtime.Dockerfile`): Debian bookworm with Cloud's base-image tools (`git curl ca-certificates gnupg zip unzip gettext-base`, `pg_dump` 18 from PostgreSQL's repository), the release binary in `/var/www/bin` on the `PATH`, the app in `/workspace`, a non-root user. 383 MB |
| `LARAVEL_CLOUD`, `PORT`, `APP_ENV=production`, `TRUSTED_PROXIES` unset | all set so; the server printed `Server running at http://[::]:8080` and `/proc/net/tcp6` shows it listening on `::` |
| App cluster, `indexing` and `ondemand` worker clusters, the scheduler | `app` (1 CPU, 1 GB), `worker` (`queue:work --queue=indexing,default --concurrency=2`, 1 CPU, 1 GB), `worker-ondemand` (`--queue=ondemand --concurrency=1`, 0.5 CPU, 768 MB), `scheduler` (`schedule:work`, 0.25 CPU, 256 MB): the commands of `docs/ops/LARAVEL-CLOUD.md` |
| The deploy step | `migrate`: a one-shot `context9-server migrate --force` that the app waits for. It applied 7 migrations to the eval database as it stood before this milestone |
| Serverless Postgres 17 | `pgvector/pgvector:pg17`, 1 CPU, 2.5 GB, with TLS (`sslmode=require`; the self-signed certificate was accepted, so no fallback to plain TCP was needed; `pg_stat_ssl` showed every connection encrypted) |
| The embedding provider | Ollama's `nomic-embed-text` through its OpenAI-compatible `/v1`, 1.5 CPUs, 1 GB, 768 dimensions, the hosted profile's 5-second query timeout |
| Object storage for backups | Versity's S3 gateway (`ghcr.io/versity/versitygw`): quay.io's MinIO image would not pull on this machine (401) |
| Logs | stderr (`LOG_CHANNEL=stderr`): Cloud's socket channel does not exist here |
| Process restarts | `restart: unless-stopped` with `init: true`, so that killing the server process restarts the container |

Together the services take 5.75 CPUs and 6.75 GB (the brief allows 6 and 7). The on-demand worker and the database are smaller than the Cloud sizes they stand for (1 CPU, 1 GB; 1 CU is 1 vCPU and 4 GB), to fit.

The stack's data is a copy of the eval corpus (12 libraries, 12,698 snippets at nomic's 768 dimensions), made with `cp -c` from `/tmp/context9-eval-data`. The first `up` gives the database a random password and the name `context9`.

### Deviations and where it cannot be Cloud

- **No Cloudflare WAF, path blocking or edge cache; no real proxy hop shape.** One nginx stands for both hops, so `X-Forwarded-For` here is `<forged>, <caller>`; Cloud's may have one more entry (the unverified item of `LARAVEL-CLOUD.md`, "Client IP").
- **No scale to zero, no Cloud log socket, no autoscaling, no spending limit.**
- **`GITHUB_TOKEN` is a placeholder** (`rehearsal-placeholder-not-a-token`), not empty: production refuses an empty one while on-demand is on. It is sent only to api.github.com, which the app cannot reach. Nothing here calls GitHub or OpenRouter; the OAuth values are fake and nobody logs in.
- **`INGEST_ALLOW_LOCAL=true` on the `worker` only**, so that `library:add` and its runs can use `file://` fixtures in place of a git daemon (the app and the on-demand worker, which face callers, keep the production setting). The brief's `git-daemon` service is replaced by a read-only `/fixtures` volume.
- **The anonymous limit is lifted** (`LIMIT_ANON_PER_MINUTE=1000000`) for three load-test scenarios only (`rehearse.sh up --loadtest`).
- **Check 14's takedown is its effect applied by SQL**, as the operator's page needs a GitHub session; the route is covered by `tests/moderation.rs`.
- **Check 5 sends 62 and 20 lookups, not 80**: the anonymous 60 a minute would answer the rest first.

## The commands

```
deploy/rehearse.sh build                      # context9:m5-cloudlike
deploy/rehearse.sh up                         # first run: data, certificates, secrets; then compose up --wait
deploy/hostile.sh                             # all 14 checks (about 3 minutes), restarting the stack once with METRICS_TOKEN
deploy/rehearse.sh up --metrics --loadtest    # then, for the load test
NETWORK=context9-m5-rehearsal_internal TARGET=https://context9.localtest.me \
  CONNECT_TO=context9.localtest.me:443:edge:443 LIBRARY=/chalk/chalk METRICS_TOKEN=... \
  scripts/loadtest.sh warm cold embedder-stalled         # and, after `rehearse.sh up`, `flood`
docker exec -e BACKUP_S3_ENDPOINT=http://s3:7070 -e BACKUP_S3_BUCKET=backups ... context9-m5-rehearsal-worker-1 context9-server backup:run
deploy/restore-drill.sh <the object, fetched> <the private key>
deploy/rehearse.sh down
```

## The hostile checks

`deploy/hostile.sh`, final run, 14 of 14 (`exit 0`):

1. **PASS.** 100 requests under forged X-Forwarded-For: 61 answered (the 60 a minute plus its refill), remaining down to 0, 39 got 429; two other addresses count apart (a: 59 then 58, b: 59)
2. **PASS.** 127.0.0.1:8080 refuses, 172.27.0.7:8080 is unreachable from another network, the host listens on nothing at 8080
3. **PASS.** docker compose ps: only the edge publishes a port (127.0.0.1:8443)
4. **PASS.** /metrics: 404 unset, 401 for a wrong token, 200 for the right one
5. **PASS.** one network: lookups 1-10 spent quota (503), 11-20 got 429; 31 keys: the global hourly cap stopped lookup 61 of 62 (80 distinct names were not sent: the anonymous 60 a minute would answer first)
6. **PASS.** the 105,470-section repository with 9 previous versions ended in 6s: failed: over the limit of 100000 snippets across the library's versions; the small library's reindex finished after 6s, while it ran
7. **PASS.** a 10 MB body to /mcp, /api/v2/feedback and /submit: 413 through the edge and 413 from the app directly; the edge limits nothing under 500 MB
8. **PASS.** 1 warm-up, then 500 HTTP and 500 /mcp query-docs: no further embedding, 1000 cache hits (500 of 500 answered 200 on each)
9. **PASS.** embeddings paused: context answered 200 with X-Context9-Degraded: lexical in 5s, /ready says ["embedder"], / renders
10. **PASS.** a revoked key and a malformed ctx9sk- key both get 401
11. **PASS.** 700 keyed requests in 1s: the first 600 passed, then 608 in all (the limit plus 1s of refill), and request 608 got the first 429
12. **PASS.** a POST to /account/keys without a CSRF token: 403, X-CSRF-Error: token-mismatch (laravel-rust 0.5 answers no 419)
13. **PASS.** app and worker killed with SIGKILL: restarted (restart counts 0, 0 to 1, 1), /ready 200 after 4s
14. **PASS.** answered 200 with Cache-Control: private, max-age=300; after the takedown the next request got 404 (not the cached answer, Cache-Control: none)

## What the load test said

`docs/m5/LOADTEST.md`, "Results". In short: a cache hit answers in 7 to 10 ms at the median, a cold query that must be embedded in 19 ms at the median and 476 ms at p95 while most of its callers are answered from full text, a stalled embedder is never waited on for more than the 5-second timeout, and a flood from one address (forged `X-Forwarded-For` or not) gets one network's 60-a-minute share and no more.

## The minor of Task 11: session rows

An anonymous visitor without a cookie gets one `sessions` row per page request: 100 cookie-less requests to `/`, `/about`, `/login` and `/takedown` added 100 rows (a row is 426 bytes of payload, about 1.1 KB with its index); 100 requests to `/api/v2/libs/search` added none (the API group starts no session); a browser that keeps its cookie reuses its row. The growth is bounded by the page throttle (`throttle_pages`, 120 a minute per client network) and by expiry: rows live `SESSION_LIFETIME` (120 minutes) and the framework deletes the expired ones on 2 of every 100 requests. So one network adds at most 120 rows a minute, at most about 14,400 rows (about 15 MB) at rest after the two hours, and a hostile caller who has many networks multiplies that by their number. Nothing here needs a change; the cost is the one the database queue and cache tables already carry.

## Backup and restore

`backup:run` ran by hand inside the `worker` container, to the S3 stand-in, with a throwaway gpg key: `backup: context9-20261225T115724Z.dump.gpg, 52727206 bytes, 5 s`. `deploy/restore-drill.sh` on that object restored 13 libraries, 22 versions and 12,698 snippets in 7 seconds and answered a `query-docs` (`/django/django`, 20,887 bytes). The record is in `docs/ops/RESTORE-DRILL.md`.

## Failures hit, and how each was fixed

- **`hostile.sh` on macOS' bash 3.2**: no `declare -A`, and an empty array under `set -u` is an error. Rewritten with `printf -v` and a length test.
- **Check 1** first read as a failure: 61 requests answered, not 60, because the limit is a GCRA bucket that refills 1 a second while 100 requests run; and `docker run --rm` boxes in turn get the same address, so the "other addresses" were one. The check now expects the limit plus a few seconds' refill and keeps two boxes alive at once.
- **Check 1 with `--remote`** failed on the first production boot on margin alone: the 20 requests took 7.3 s, about 6 tokens refilled and the counter stopped at 46 where the script wanted 43 or lower. The threshold now follows the time the loop took.
- **Check 5** met the API's own 429 after check 1 had emptied this network's anonymous bucket: it now clears the cache table (where the buckets live) first.
- **Check 9** returned 500 for a query that had no full-text match while the embedder was down. That is by design (`src/retrieval/search.rs`: a failed embedding and nothing found is an error, so a provider outage is never cached as "not found"; a *shed* query answers `404`). The check now asks a question the library's words can answer. An agent that asks something with no lexical match during an outage gets a 500 until the provider returns.
- **Check 11** (601st request 429): GCRA lets 600 plus a second's refill through; the check sends 700 and requires the first 600 to pass and a 429 soon after (the first came at request 607).
- **Check 13**: `docker kill` is a manual stop to Docker, and no restart policy brings the container back. The services run with `init: true` and the check kills the server process inside, which makes the container exit and restart, as Cloud restarts a process that dies. The nginx edge also kept the old address of a recreated `app`; it now resolves `app` again every 2 seconds.
- **The S3 gateway** needs extended attributes, which a macOS bind mount lacks: it uses a named volume.
- **Check 7** read a 502 once in about 12 requests to `/api/v2/feedback`: the app answers 413 and closes the connection while nginx is still sending the 10 MB body, and nginx then reports its own 502. Asked directly the app answers 413 every time (6 of 6, and 3 of 3 per run). The check tries each path up to 5 times and asks the app directly. A caller who sends an oversized body through a streaming edge may see a 502 instead of the 413; the body was refused either way.
- **The load test's first pass** met the anonymous 60 a minute, which is not what `warm`, `cold` and `embedder-stalled` measure: `--loadtest` lifts it for those three.

## What the rehearsal cannot show

- **The client address behind Cloud's two hops** (above): settled by GO-LIVE step 8's two-network check.
- **Whether Cloud's edge keeps a `Cloud-Request-ID` a caller sent**: here nginx overwrites it. GO-LIVE's probe settles it.
- The four new web pages (`/submit`, `/report`, `/admin/queue`, `/admin/status`) were not opened in a browser, for want of a GitHub login; they are tested with the framework's fakes, and GO-LIVE's first boot opens each once.
- Sentry with a real DSN, Cloud's real log channel, the real OpenRouter's latency (the load numbers use a local Ollama).
