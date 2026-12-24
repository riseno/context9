# context9 M5 (Hosting) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** context9 ends this milestone *deploy-ready*: a hostile-traffic-safe server with GitHub-login free keys, a web UI, moderated community submission, caching and load shedding, observability, a production compose stack with TLS, backups and a runbook, all rehearsed end to end on an arm64 box that mimics the free-tier VM, and a measured capacity report. Nothing is deployed, no DNS or account is touched.

**Architecture:** One release image (server, queue worker, scheduler) behind Caddy on one box with Postgres and a CPU Ollama, all on an internal Docker network; only Caddy publishes ports. Identity is a GitHub id and login (custom no-scope OAuth driver), keys are `ctx9sk-` bearer tokens stored as SHA-256 and checked by a `RequestGuard`, and one `throttle` middleware picks the limit by caller class. Reads go through a response cache keyed on library, served generation and query hash before any embedding is computed; under load the embedding work is shed first (lexical-only answers), then anonymous callers get 429. On-demand and submissions share one validation path (`ondemand::policy`, `precheck`), run on their own queue with their own caps, and submissions the registries do not vouch for wait for the operator. The web UI is Inertia v3 + React + Tailwind built in the image.

**Tech Stack:** Rust 1.99 / edition 2024, `laravel-rust` 0.5 (`database-postgres`, `ai`), Postgres 17 + pgvector, Ollama (`nomic-embed-text`), Inertia v3, React 19, Tailwind 4, Vite Plus (`vp`), Caddy 2, `age` + `rclone` for backups. One optional Rust dependency (`sentry`, behind a cargo feature that is off in the release image). No other new crate.

**Spec:** `docs/PLAN.md` §6 M5 (T31–T37), "Website quality (a later milestone)", §5 and §7 (decisions 2, 3, 6, 9, 10); `docs/CONTRACT.md` (shapes to keep); `docs/superpowers/plans/2026-12-23-context9-m4-ranking.md` (format) and the review history, restated in [Review ledger](#review-ledger) so the implementer needs neither report: `/tmp/context9-od-review-report/report.md` (on-demand, incl. Re-review) and `/tmp/context9-m4-review-report/report.md`.

**Base:** branch `ranking-quality` at `497df5f` (M4 plus its review fixes, `laravel-rust` 0.5). This plan's branch is cut from it.

## Global Constraints

- Rust 1.99, edition 2024; `laravel-rust = "0.5"`; the app crate's `[lib] name = "app"`. The compatibility surface keeps its shape (`resolve-library-id`, `query-docs`, `/api/v2/libs/search`, `/api/v2/context`, `/mcp`); everything new is an addition. No "Context7" branding in user-visible text.
- Laravel Rust APIs come from the docs bundled with the crate, `~/.cargo/registry/src/*/laravel-rust-0.5.0/docs/*.md`. Read the doc named in each task first; never guess from PHP Laravel or other Rust frameworks. Docs used: `social-login.md` (Adding providers, Testing), `authentication.md` (Stateless authentication, Fallback guards, Optional authentication), `session.md`, `rate-limiting.md` (How requests are counted, Choosing a limit for each request, Limiting your own code), `middleware.md` (Trusting proxies, Trusting hosts), `cache.md` (Retrieve and store, Atomic locks, Testing), `inertia.md` (Shared data, `error_page`, Testing, SSR), `head.md`, `errors.md` (Error pages, Rendering errors), `logging.md` (Formats, Sentry, Request context), `deployment.md`, `scheduling.md`, `http-client.md` (Faking responses, Timeouts), `validation.md`, `testing.md`, `migrations.md`, `schema.md`, `queues.md`, `workflows.md`, `console.md`.
- Follow `AGENTS.md` and the skills under `.agents/skills/` for the area you touch (`inertia-frontend` for every page, `auth-and-authorization` for Tasks 6–8, `database-and-models`, `testing-laravel-rust-apps`, `queues-and-workflows`). Lean handlers, one resource per module, comments only for a non-obvious why, `ponytail:` comments for deliberate corner-cuts that name the ceiling. Frontend: `npm run types:check` and `npm run check` pass, no external fonts, scripts or images (self-hosted assets only).
- **Tests wipe the database they run against.** Never point `DATABASE_URL` at the demo stack (compose project `context9`, Postgres on 5432, server on 8091, which must not be touched: no restart, no signal, no use of its Postgres, Ollama or worker). Own test database:
  `docker run -d --name context9-m5-test-pg -p 127.0.0.1:55470:5432 -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9_test --tmpfs /var/lib/postgresql/data pgvector/pgvector:pg17`
  `export DATABASE_URL=postgres://postgres:password@127.0.0.1:55470/context9_test CARGO_TARGET_DIR=/tmp/context9-m5-target TMPDIR=/tmp` (a target directory of this worktree's own; a shared one gives stale artifacts and ICEs). All scratch (clones, rehearsal data, backups, load-test output, node caches) under `/tmp/context9-m5-*`; if `/tmp` is not mounted, stop and ask. Delete what you created when done and report it.
- Baseline: run `cargo test --workspace` before Task 1 and record the passed/ignored counts in the Task 1 commit message (the base had 550+ passed, 2 ignored; use what you measure). A task never lowers the passed count.
- Every task ends green on `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` (plus `npm run types:check && npm run check` once Task 1 has landed and the task touches `resources/js`), then the ai-slop-cleaner pass over the files it touched, then a commit. Frequent commits: one per task, conventional-commit style as in `git log`.
- **Privacy rule.** The only personal data stored is the GitHub numeric id and login. No email, name, avatar or OAuth token is read into a model, a log line or a metric. Full client IPs appear in no log line and no table; the client *network* (IPv4 /32, IPv6 /48 as `ip_network()` returns it, see Task 2) is used for limits and never persisted except as hashed rate-limit keys.
- **Exposure rule.** Everything reachable from outside must hold against a hostile caller: bounded memory, time, disk and worker time per request, per lookup and per submission. A new route lands with its limit in the same task.
- The repo stays private/local: commit on this branch, no push, no remote. The cloud deploy, DNS and every account sign-up are the owner's separate step ([Task 25](#task-25-owner-go-checklist-and-close-out)); no task performs them.
- Out of scope: paid tiers, email, password login, private-repo indexing, SSR (see Decisions), a CDN at launch, client guides and the seeded corpus (M6), code tools.

## Decisions this plan makes

(So the implementer does not need to ask. Where this differs from the creator's brief, the report to the owner says so.)

1. **Auth.** GitHub OAuth only, through a custom `social::Driver` registered as `github` that requests **no scopes** (the built-in driver asks for the email address; ours reads `/user` for `id` and `login` and nothing else). Session login for the website, bearer keys for API and MCP. An operator is a GitHub id in `OPERATOR_GITHUB_IDS` (comma list); there is no role column and no admin password. `INGEST_ADMIN_TOKEN` keeps guarding the existing machine routes (`/v2/add/repo`, `/v2/refresh`) and is not used by the browser.
2. **Keys.** `ctx9sk-` + 43 base64url characters (32 random bytes). Stored as `sha256` hex only, shown once, at most 3 active per user, revocable, `last_used_at` written at most hourly. SHA-256 and not a slow hash because the secret is 256 bits of randomness. A key that is well-formed and unknown or revoked answers **401** (never silently downgrades to anonymous, so a revoked key is noticed). A key never unlocks a feature: it changes only the limit class and attributes submissions.
3. **Account-farming.** A login is refused a key until the GitHub account is 30 days old (`created_at` is in the `/user` payload; the token is not requested for anything else). Global ceilings (Task 8) hold no matter how many keys exist, so farming buys a bigger slice of a bounded pot, not a bigger pot.
4. **Limits.** One middleware `throttle_api` (Task 8) chooses by caller class: anonymous per client network 60/min (the existing figure), keyed per key 600/min. On-demand triggers: per network 10/h, per key 30/h, global 60/h and **a daily global cap of 300**; submissions 5/day/user. Writes by anonymous callers do not exist: submit and report-with-text need a login (this tightens PLAN §5's "5/day/IP anonymous").
5. **Submission** = on-demand's validation, not a second implementation. A submitted repository that a package registry names (the same lookup on-demand does by repository name) is queued exactly as an on-demand lookup would be; anything else waits as `pending_review` and is indexed only after an operator approves it. Approval waives only the star floor (as `ONDEMAND_TRUSTED_OWNERS` does); licence, host, size and policy checks run again at approval and at index time. llms.txt and website sources are never auto-queued from a lookup in production (Review ledger L10); they come in only through the moderation queue.
6. **Cache.** Response cache for `/api/v2/context` and `/api/v2/libs/search` in the framework cache (`CACHE_STORE`), checked **before** the query is embedded. Key: `ctx:{slug}:{version_id}:{generation}:{sha256(query|language|type|budget)}`; the served generation is in the key, so a re-index invalidates by construction and no purge exists. Only 200 answers from a finalized, served version are stored; `202`, `429`, `503`, `404` and anything touching an on-demand lookup never are. `ETag` (SHA-256 of the body) and `Cache-Control: public, max-age=300, stale-while-revalidate=3600`; `If-None-Match` answers 304. The answer does not depend on who asks, so a shared cache or CDN may hold it; **no CDN is used at launch.**
7. **Shedding order** (PLAN §5), concretely: (a) cache hit: no embedding, always served while the process is up; (b) the embedding permits are exhausted or the last 20 query embeddings' p95 exceeds `SHED_EMBED_P95_MS` (default 8000): answer **lexical-only** with `X-Context9-Degraded: lexical`; (c) in-flight requests above `SHED_MAX_INFLIGHT` (default 64): anonymous callers get `503` + `Retry-After`, keyed callers still pass up to twice that; (d) the per-class throttle 429. The M4 full-text fallback (`2ebed12`) is the lexical path.
8. **Proxy.** Only Caddy sits in front. `TRUSTED_PROXIES` (comma list of CIDRs, default empty = trust nothing) feeds `middleware.trust_proxies`; production compose sets the Docker network's CIDR, never `"*"` (with a CDN in front `"*"` reports the wrong hop, the docs warn). `GET /` through Caddy must show the client's address, not Caddy's.
9. **Metrics** are a hand-written Prometheus text endpoint (`GET /metrics`, bearer `METRICS_TOKEN`, off while unset, and Caddy also refuses it from outside): no metrics crate. In-process counters are `AtomicU64`s in `src/observability/metrics.rs`; queue depth and run states are read from Postgres at scrape time. "Alerts the operator can see" are three things: the operator status page (`/admin/status`), `docs/ops/alerts.yml` (Prometheus rules for an operator who runs one), and a scheduled `alerts:check` command that POSTs to `ALERT_WEBHOOK_URL` (ntfy, Discord, Slack-compatible; off while unset) once per new condition.
10. **No SSR.** SSR would add a Node process (RAM on a small box) and the library pages are for people who arrive by search; revisit in M6. `INERTIA_SSR=false` in production.
11. **Deployment unit.** `deploy/compose.prod.yaml` + `deploy/Caddyfile` + `deploy/*.sh`, single box, `restart: unless-stopped`, resource limits sized for 4 vCPU / 8 GB (the conservative end of the free ARM tier; the best case, 4 OCPU / 24 GB, only helps). Secrets live in `deploy/.env.production` (mode 0600, git-ignored), generated by `deploy/gen-secrets.sh`; nothing secret is in the image or compose file. Rehearsal host: this Mac's Docker running `linux/arm64`, with `cpus: 4` and `mem_limit: 8g` on every service, TLS from Caddy's internal CA at `https://context9.localtest.me:8443`.
12. **Capacity is measured, not asserted.** PLAN §5 assumes CPU embedding at 50–150 snippets/s; the demo measured 61 snippets in 77 s (about 0.8/s). At 0.8/s one million snippets take about 14 days, not 3–6 hours, so "500 libraries in M5" is not a feasible acceptance test. Task 24 indexes a time-boxed sample of real libraries (at least the 12 eval-corpus libraries), measures bytes/snippet and throughput on them, measures query latency on synthetic rows to 1M, and *states* the library count the box holds with the arithmetic shown. If the measured throughput is below 5 snippets/s the report says what that does to launch scope (a smaller seed, or a faster embedding path) instead of hiding it.

## Review ledger

Every open item from the two reviews, and where it ends up. "Closed at base" means fixed by a commit on `ranking-quality`; the named test or commit is the evidence, and the task listed adds only what is new.

| Item | State at `497df5f` | Where |
| --- | --- | --- |
| od H1 wrong repository, N1 star-buying, N2 hand list | Closed at base (`bc213d3`, `d118b44`, `15c2f0f`; alias list gone). Residual: a squatter with 100+ stars and the package's name. | Accepted risk R1; rehearsal probe in Task 23 |
| od H2, H3, H4, M2–M5, L1–L3, L5, L7, L11, N3, N4, N5 | Closed at base (od re-review table; `762d14e`, `497df5f`, M4 Task 5) | — |
| **od M1 left**: a lookup's run is bounded only by operator caps; shares the `indexing` queue | **Open** | Task 4 |
| **od N6** unknown-stars names stop resolving when GitHub rate-limits; token not required | Partly closed (`15c2f0f`: tried again, never taken unchecked) | Task 3 (`GITHUB_TOKEN` required, behaviour documented), Task 19 (metric) |
| **od N7** Postgres and Ollama published on every interface | **Open** (`compose.yaml`) | Task 20 |
| **od L4 left** a rejection is kept 168 h and outlives a config change | **Open** | Task 4 |
| **od L6** proxy and IPv6 flood: no `trust_proxies`; a /48 holds 65,536 /64 quotas | **Open** | Task 2 (proxy, network unit), Task 8 (global and daily caps) |
| **od L8** a run over 45 minutes reads as "indexer is not running" | **Open** | Task 4 |
| **od L9** GitHub body read in full before its cap | **Open** | Task 4 |
| **od L10** llms.txt fallback has no licence gate or host list | **Open**, decided: not auto-queued in production | Task 4, Task 10 |
| **od L12** release image ships no frontend build | **Open** | Task 1 |
| **od L13** `served_result` repeats `resolve_libraries`' SELECT | **Open** (nit) | Task 4 |
| od "Re-review: no-go for anything reachable from outside" | Stands until the exposure gate passes | Task 23 (hostile-traffic rehearsal), Task 25 |
| **m4 L3** `trust::recompute_all` stops at the first failing library | **Open** | Task 5 |
| **m4 L8** `workflow:recover` runs only when the indexing queue is idle | **Open** | Task 5 |
| **m4 L9** the language boost (0.02) outweighs any rank | **Open** | Task 5 |
| **m4 L10** a root `conf.py` naming `.txt` makes every `.txt` reST | **Open** | Task 5 |
| m4 H2 remnant: a repeated heading merges two snippets (needs a parser section ordinal) | Deferred in `DECISIONS.md` | Accepted risk R2 |

Accepted risks (each is in `docs/SECURITY-MODEL.md`, Task 10, with the signal that would end the acceptance):
- **R1** stars can be bought past the 100-star floor; a registry name can be squatted by a repository with 100+ stars. Bounded by: the docs served are the repository's, quotas, the moderation takedown, and the trust score weighting what an owner cannot set.
- **R2** one section can still lose a second snippet of the same title (ranking, not safety).
- **R3** GitHub accounts older than 30 days can be bought; the global caps bound the damage.
- **R4** the prompt-injection screen is heuristic: it flags and strips controls, it does not prove text benign.
- **R5** one box: an outage while the VM is reclaimed lasts until a restore; backups bound the loss to a day.

## Review Focus

Failure modes the brief implies that no feature task would otherwise test. Each has a test in the owning task.

1. A client sends `X-Forwarded-For: 1.2.3.4` directly to the app (not through Caddy), or with a forged list through Caddy: it must not change the network the quota counts (Task 2).
2. One huge run per lookup: a repository with 10 `previousVersions` and 100k snippets from a package name must stay inside the on-demand caps and never occupy the operator queue (Task 4).
3. A key leaked in a log, an error page, a metric label or an Inertia prop: never, including on a 401 for a malformed key and in the debug page (Tasks 7, 17).
4. A cached answer for a library that was re-indexed, taken down or disallowed must not be served after (Tasks 10, 15).
5. A cached `202`/pending/`429` response: never stored; a cache hit that skips the throttle: never (Task 15).
6. The embedder is down, slow, or stuck holding every permit: reads still answer (lexical), with the degraded header; `/ready` says so; no request waits past its timeout (Tasks 16, 18).
7. Every web error (404, 403, 419, 429, 500, 503, a panic) renders a page, as HTML to a browser and as JSON to a client that wants JSON, in the production image (Task 1).
8. A submission that is a private repo, a fork bomb of a 5 GB clone, a non-OSI licence, a host not allowed, a duplicate of an existing library, or a repeat of a rejected one: refused with a reason, nothing queued, quota spent only where stated (Task 9).
9. The operator pages for a logged-in non-operator, an operator who was removed from `OPERATOR_GITHUB_IDS` mid-session, and a CSRF-less POST: 403 each (Task 13).
10. A takedown must hold: the library never re-indexes, never resolves, its cached answers are unreachable, and a later on-demand lookup of the same name or ID does not bring it back (Task 10).
11. A restore from last night's dump onto an empty box serves the same answers (Task 21).
12. `GITHUB_TOKEN` empty in production with on-demand on: the server refuses to start and says why (Task 3).

---

## File Map

```
Dockerfile                                  node stage builds assets; image ships resources/views and public/build      (T1)
resources/views/app.html, resources/css/app.css   self-hosted fonts, no bunny.net                                         (T1)
resources/js/pages/*.tsx, resources/js/components/*.tsx   web UI                                                          (T1, T11–T14)
src/http/middleware/security_headers.rs     CSP, nosniff, frame, referrer, HSTS-by-proxy                                  (T1)
src/http/middleware/client_network.rs       record_client_network + client_network() (moved from ondemand::request)        (T2)
src/config/production.rs                    Production section, boot checks, `config:check`                              (T3)
src/config/limits.rs                        Limits section: anon/key/on-demand/daily/shed numbers                         (T8)
src/ondemand/request.rs, status.rs, source.rs, src/ingest/host.rs   caps, own queue, rejection TTL, staleness            (T4)
src/models/user.rs, src/models/api_key.rs, database/migrations/2026_12_30_*   users (github id, login), api_keys          (T6, T7)
src/http/handlers/auth.rs, account.rs       GitHub login/logout, key create/revoke                                        (T6, T7)
src/http/guards.rs                          ApiKeys RequestGuard, OperatorOnly middleware                                 (T7, T13)
src/http/middleware/throttle.rs             throttle_api                                                                  (T8)
src/submissions/{mod,validate,review}.rs, src/models/{submission,report,takedown}.rs   submission + moderation              (T9, T10)
src/safety/screen.rs                        prompt-injection screen, control stripping                                   (T10)
src/http/handlers/{libraries,submit,admin,pages}.rs   web handlers (Inertia)                                              (T11–T14)
src/retrieval/cache.rs                      response cache key + ETag                                                     (T15)
src/retrieval/shed.rs                       embedding permits, p95 window, in-flight gate                                 (T16)
src/observability/{mod,metrics,alerts}.rs, src/http/handlers/ops.rs, src/console/ops.rs   logs, /metrics, /ready, alerts   (T17–T19)
deploy/{compose.prod.yaml,Caddyfile,.env.production.example,gen-secrets.sh,backup.sh,restore-drill.sh,rehearse.sh,install.sh}   (T20–T23)
scripts/{loadtest.sh,capacity.sh,image-smoke.sh}                                                                           (T1, T16, T24)
docs/{SECURITY-MODEL.md,COSTS.md,ops/*.md,ops/alerts.yml,m5/*.md}, docs/{PLAN,CONTRACT,QUICKSTART}.md, .env.example       (T10, T19, T22–T25)
tests/{web_shell,client_network,production_checks,ondemand_caps,ondemand_reject,auth_github,api_keys,limits,submissions,moderation,safety_screen,web_pages,cache_response,shed,observability,m4_deferred}.rs
```

Order: 1 → 2 → 3 first (nothing is safe to expose before the shell, the proxy and the boot checks). 4 and 5 need 2. 6 → 7 → 8 (8 needs 2, 7). 9 needs 4, 6, 8; 10 needs 9. 11 needs 1; 12 needs 11; 13 needs 6, 7; 14 needs 9, 10, 13. 15 needs 8; 16 needs 15. 17 → 18 → 19 need 2. 20 needs 4, 19; 21 needs 20; 22 needs 20; 23 needs everything before; 24 needs 23; 25 last. Tasks 4, 5, 6, 11 can run side by side.

---

### Task 1: The web shell renders in the release image

Fixes L12 and "GET / must stop returning 500; every error page must render".

**Files:**
- Modify: `Dockerfile`, `resources/views/app.html`, `resources/css/app.css`, `.dockerignore`, `src/routes/web.rs`, `src/http/middleware/mod.rs`, `src/http/handlers/mod.rs` (`not_found` stays JSON for `/api` and `/mcp` only), `.gitignore`
- Create: `src/http/middleware/security_headers.rs`, `resources/js/pages/Error.tsx` (replace the scaffold), `public/fonts/*` (two self-hosted woff2 files, licence in `public/fonts/LICENSE.txt`), `scripts/image-smoke.sh`, `tests/web_shell.rs`

**Interfaces:**
- Produces: `security_headers` middleware (`#[middleware] async fn security_headers(request: Request, next: Next) -> Response`) appended to the `web` group: `Content-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin`, `X-Frame-Options: DENY`. `web::routes` ends with a fallback that renders the Inertia `Error` page for non-API paths. `scripts/image-smoke.sh <image> <port>`: runs the image with `APP_ENV=production`, `INERTIA_SSR=false`, no Vite dev server, and fails unless `/`, `/nope`, `/up` answer as the tests below say.
- Consumes: nothing from earlier tasks.

- [ ] **Step 1: Write the failing tests** in `tests/web_shell.rs`, with the app configured for production-like rendering (`APP_ENV=production`, `APP_DEBUG=false` via `app::testing::configure().with_envs`, a `public/build/manifest.json` produced by `npm run build` in a `#[ctor]`-free helper that skips with a clear message if `public/build` is missing; Step 3 makes the build part of the test setup instructions): `home_renders_html` (`GET /` is 200, `text/html`, body contains `<div id="app"`), `unknown_web_path_renders_the_error_page` (`GET /nope` is 404 with `Accept: text/html`, an Inertia page `Error` with props `error.status == 404`; with `Accept: application/json` it is `{"message": "Not Found"}`), `forbidden_and_throttled_render` (a route that aborts 403 and one that exceeds `Throttle` render `Error` with 403 and 429 and a `Retry-After` header), `server_error_renders_without_leaking` (a handler that panics answers 500 `Error` page whose body contains neither the panic text nor a path), `api_and_mcp_keep_json_404` (the existing `tests/not_found.rs` cases still pass untouched), `security_headers_present` (the four headers above on `/`), `no_external_hosts` (the rendered `/` body contains no `http://` or `https://` URL other than `APP_URL`'s host).
- [ ] **Step 2: Run** `cargo test --test web_shell` — Expected: FAIL (`/` answers 500 without `public/build`; fonts link to bunny.net).
- [ ] **Step 3: Implement.** (a) `Dockerfile`: add a `node:22-bookworm-slim` stage that runs `npm ci && npm run build`; copy `resources/views`, `public/` and `public/build` into the final image; the final stage runs as a non-root user `context9` (uid 10001) owning `storage` and `/var/lib/context9`. (b) `resources/views/app.html`: delete the bunny.net `<link>`s; `app.css` declares `@font-face` from `/fonts/*.woff2`. (c) `security_headers.rs` as above, appended in `src/app.rs` `middleware.web`. (d) `web::routes`: `route.fallback(web_not_found)` rendering the Inertia error page for a request that does not start with `/api/` or `/mcp`; keep `handlers::not_found` (JSON) for those. (e) `errors.render` in `src/app.rs` returns the Inertia `Error` page for web requests (docs: `errors.md`, Error pages; `HandleInertiaRequests::error_page` already returns `Some("Error")`). (f) `Error.tsx` renders `error.status`, a one-line message per status (404, 403, 429 with the wait from the `Retry-After` header passed as a prop, 500, 503) and a link home.
- [ ] **Step 4: Run** `npm ci && npm run build && cargo test --test web_shell && cargo test -p app --test not_found --test welcome` — Expected: PASS.
- [ ] **Step 5: Image check.** `docker build -t context9:m5 .` then `scripts/image-smoke.sh context9:m5 18092` — Expected: `/` 200 HTML, `/nope` 404 HTML page, `/up` 200, an `Accept: application/json` `/nope` is JSON. (Build cache and `docker save` output go under `/tmp/context9-m5-*`.)
- [ ] **Step 6: Commit** `fix(web): the release image builds the frontend, every web error renders a page, and no asset is fetched from another host`.

**Done when:** the three commands above pass; `scripts/image-smoke.sh` is in the commit; the baseline test counts are in the message.

---

### Task 2: The client's network, behind the proxy

Fixes od L6 (proxy half) and Review Focus 1.

**Files:**
- Create: `tests/client_network.rs`
- Modify: `src/app.rs` (`middleware.trust_proxies`), `src/config/mod.rs` and `src/config/production.rs` stub (the `TRUSTED_PROXIES` field lives in Task 3's section; here it is read from the environment through `laravel::env`), `src/http/middleware/client_network.rs` (`pub fn client_network() -> String` moves here from `src/ondemand/request.rs`; callers updated), `src/routes/web.rs`, `src/routes/mcp.rs`, `src/routes/api.rs` (the middleware on every route, not only the three that have it)

**Interfaces:**
- Produces: `crate::http::middleware::client_network() -> String` (the value `record_client_network` stored, `"unknown"` outside a request). The quota, feedback and (later) throttle code call only this. `TRUSTED_PROXIES` accepts CIDRs (`172.16.0.0/12,10.0.0.0/8`); empty means no proxy is trusted.
- Consumes: nothing.

- [ ] **Step 1: Write the failing tests** (`tests/client_network.rs`, using `with_ip`, see `testing.md`): `forwarded_for_is_ignored_when_no_proxy_is_trusted` (client `203.0.113.9` sends `X-Forwarded-For: 1.2.3.4`; the recorded network is `203.0.113.9`), `trusted_proxy_exposes_the_last_hop` (`TRUSTED_PROXIES=172.18.0.0/16`, peer `172.18.0.2`, header `10.0.0.1, 198.51.100.7`; network is `198.51.100.7`, not the spoofed first entry), `a_spoofed_chain_through_the_proxy_cannot_choose_its_network` (header `1.1.1.1, 2.2.2.2, 198.51.100.7`: still `198.51.100.7`), `ipv6_hosts_in_one_48_share_a_network` (two addresses in `2001:db8:1::/48` differ in the /64 and give the same string; `2001:db8:2::1` differs), `every_public_route_records_it` (a request to `/`, `/mcp`, `/api/v2/libs/search`, `/api/v2/context`, `/api/v2/feedback` each leaves a non-`unknown` value).
- [ ] **Step 2: Run** `cargo test --test client_network` — Expected: FAIL (`unknown`, and `/48` grouping absent).
- [ ] **Step 3: Implement** the move and `trust_proxies` from `TRUSTED_PROXIES`; the /48 grouping is applied in `client_network()` for IPv6 (so a /64 rotation inside a /48 is one caller; Task 8's global caps are the second wall). Read `middleware.md` "Trusting proxies" first. Register `record_client_network` as web, api and mcp group middleware instead of per route.
- [ ] **Step 4: Run** `cargo test --test client_network --test api --test feedback --test ondemand_request` — Expected: PASS (existing per-network assertions keep passing).
- [ ] **Step 5: Commit** `fix(net): the client network comes from a trusted proxy's last hop only, IPv6 callers are counted by /48`.

**Done when:** the five tests pass and `grep -rn "fn client_network" src` finds one definition.

---

### Task 3: Production boot checks and the required `GITHUB_TOKEN`

Fixes od N6 and Review Focus 12; decision brief item 8.

**Files:**
- Create: `src/config/production.rs`, `src/console/ops.rs` (`config:check`), `tests/production_checks.rs`
- Modify: `src/config/mod.rs`, `src/main.rs` (run the checks before serving and before `queue:work`/`schedule:work`), `.env.example`, `docs/QUICKSTART.md` ("GitHub token")

**Interfaces:**
- Produces: `config::production::problems(config: &Config) -> Vec<String>` (empty = fine) and `Production { trusted_proxies, operator_github_ids, metrics_token, alert_webhook_url }` (env `TRUSTED_PROXIES`, `OPERATOR_GITHUB_IDS`, `METRICS_TOKEN`, `ALERT_WEBHOOK_URL`). `laravel config:check` prints each problem and exits 1. In `APP_ENV=production` the server, worker and scheduler refuse to start with any problem. Problems: `APP_KEY` empty; `APP_DEBUG=true`; `DATABASE_URL` password is `password`; `ONDEMAND_ENABLED` and `GITHUB_TOKEN` empty; `INGEST_ADMIN_TOKEN` shorter than 32 characters when set; `ONDEMAND_ENABLED` and `TRUSTED_PROXIES` empty (the quota would count Caddy as one caller); `SESSION_SECURE_COOKIE` false; `APP_URL` not `https://`.
- Consumes: Task 2's `TRUSTED_PROXIES`.

- [ ] **Step 1: Write the failing tests:** `empty_github_token_is_a_problem_when_on_demand_is_on` (message names `GITHUB_TOKEN` and says "5,000 requests an hour with a token, 60 without"), `no_problems_for_a_complete_production_environment`, `development_is_never_blocked` (same bad values with `APP_ENV=local` give no boot failure, only `config:check` output), one test per other problem string, and `the_token_is_never_printed` (the problems and `Debug` of `OnDemand` contain no token text).
- [ ] **Step 2: Run** `cargo test --test production_checks` — Expected: FAIL.
- [ ] **Step 3: Implement** the section and the boot hook (read `configuration.md`, "Your own configuration sections", and `deployment.md`, "Environment configuration"). QUICKSTART documents the rate-limit behaviour: authenticated GitHub API 5,000 requests/hour per token (`x-ratelimit-remaining`), a name known to several registries costs about 3 calls, a lookup the API could not answer is `Busy` and retried (never remembered as unknown, `88e1599`), and the token must have **no scopes** (a scoped token lets `precheck` see private repositories, od L9).
- [ ] **Step 4: Run** the test file and `cargo run -- config:check` with the example env — Expected: PASS; the command lists the placeholders it still wants.
- [ ] **Step 5: Commit** `feat(config): a production boot refuses an unsafe environment, and GITHUB_TOKEN is required`.

**Done when:** the tests pass and starting the server with `APP_ENV=production` and an empty token exits non-zero naming `GITHUB_TOKEN`.

---

### Task 4: On-demand runs are bounded, on their own queue, and honest about time

Fixes od M1-left, L4-left, L8, L9, L10, L13 and Review Focus 2.

**Files:**
- Create: `tests/ondemand_caps.rs`, `tests/ondemand_reject.rs`
- Modify: `src/config/ondemand.rs`, `src/config/ingest.rs`, `src/ingest/pipeline.rs` (the caps), `src/ingest/versions.rs`, `src/workflows/index_library_version.rs` (queue by origin), `src/ondemand/request.rs`, `src/ondemand/status.rs`, `src/ondemand/source.rs`, `src/ingest/host.rs` (`github_api`), `src/retrieval/resolve.rs` (`served_result`), `.env.example`, `docs/QUICKSTART.md`

**Interfaces:**
- Produces: settings `ONDEMAND_MAX_SNIPPETS` (default 5000), `ONDEMAND_MAX_FILES` (default 500), `ONDEMAND_MAX_BYTES` (default 20_000_000), `ONDEMAND_LLMSTXT` (default `false`), `ONDEMAND_REJECT_TTL_HOURS` (default lowered from 168 to 24). Workflow queue `ondemand`: runs of `origin = on_demand` use it, everything else `indexing`. `status::stale_after(version) -> bool` replaced by a heartbeat rule (below). An on-demand library's `previousVersions` are ignored with a warning (already so; now also for a library an operator later *adopts*, no change). A GitHub API body over 1 MB is refused from `Content-Length` or after at most 1 MB read.
- Consumes: Task 2's `client_network()` (the quota reads it).

- [ ] **Step 1: Write the failing tests.** `tests/ondemand_caps.rs`: `an_on_demand_run_stops_at_its_snippet_cap` (a fixture repo of 6,000 sections with the cap 5,000: the run ends `failed: over the limit`, nothing finalized, the library withdrawn, no embeddings requested past the cap), `an_on_demand_run_ignores_the_operator_caps_being_larger` (cap = min of the two), `a_lookup_never_queues_more_than_one_version` (`previousVersions` of 9 tags: 1 version row), `on_demand_runs_use_their_own_queue` (the queued job's queue is `ondemand`; an operator `library:add` job's is `indexing`), `a_full_on_demand_queue_does_not_delay_an_operator_run` (fake queue: 20 `ondemand` jobs pending; an operator refresh is still first in `indexing`), `llmstxt_fallback_is_off_by_default` (a package whose only source is a homepage `llms.txt` resolves to `Unknown`, nothing queued), `a_long_run_is_not_reported_as_stopped` (a 3-hour run whose embed slices touched `updated_at` 5 minutes ago reads `Indexing`, not "the indexer is not running"; one untouched for 3 stale windows still reads `Failed`), `github_api_body_over_1mb_is_refused_without_reading_it_all` (a faked 50 MB body with `Content-Length` is refused). `tests/ondemand_reject.rs`: `a_config_change_ends_a_remembered_rejection` (reject under `ONDEMAND_ALLOW=a/*`, change it to `b/*`/`a/*,c/*`: the next lookup asks again; the remembered key includes a hash of `hosts|deny|allow|min_stars|trusted_owners`), `rejection_expires_after_24_hours`, `served_result_and_resolve_share_one_select` (a unit test that both call `resolve::select_libraries(filter)`).
- [ ] **Step 2: Run** `cargo test --test ondemand_caps --test ondemand_reject` — Expected: FAIL.
- [ ] **Step 3: Implement** (read `queues.md` for queue names on a workflow and `workflows.md`): per-origin queue chosen where the run is started; caps applied in `pipeline.rs` where `max_library_snippets` is checked now (take the smaller for `origin = on_demand`); `status.rs` staleness uses the latest of `version.updated_at` and the newest embed job touch (`index_runs.updated_at`; the embed slice already writes it in `19dab7e`; if it does not, make each slice touch it), not a fixed 45 minutes; reject keys carry the config fingerprint; one `select_libraries` query behind `served_result` and `resolve_libraries`; `github_api` reads with a limit (look in `http-client.md` for a streaming or size-limited read; if the client buffers, check `Content-Length` first and use `.timeout`, and leave a `ponytail:` comment naming the ceiling). `scripts/stack.sh` and `compose.yaml` get a second worker `queue:work --queue=ondemand --concurrency=1`.
- [ ] **Step 4: Run** the two files plus `cargo test --test ondemand_request --test ondemand_registry --test ondemand_requeue` — Expected: PASS.
- [ ] **Step 5: Commit** `fix(ondemand): a lookup's run is capped, queued apart from the operator's, and its rejection ends with its cause`.

**Done when:** the tests pass; `docs/QUICKSTART.md` "On-demand libraries" lists the new settings; the ledger rows for M1-left, L4, L8, L9, L10, L13 can be ticked.

---

### Task 5: The M4 review's deferred findings

Fixes m4 L3, L8, L9, L10 (the ledger rows). Each is a small independent commit inside the task.

**Files:**
- Create: `tests/m4_deferred.rs`
- Modify: `src/retrieval/trust.rs` (`recompute_all`), `src/console/mod.rs` and `src/workflows/mod.rs` (recover gate), `src/retrieval/rank.rs` and `src/retrieval/search.rs` (language boost), `src/ingest/git.rs` (`conf.py` root), `docs/eval/RESULTS.md`, `docs/eval/DECISIONS.md`

**Interfaces:**
- Produces: `trust::recompute_all() -> laravel::Result<u64>` keeps its signature but skips and logs a failing library, returning the count scored (the failure count goes to `tracing::warn!` and is exposed by Task 19 as `context9_trust_failures`). `rank::language_weight(language_matches: bool, boost: f64) -> f64` multiplies a fused score (default `RETRIEVAL_LANGUAGE_BOOST=1.15`), replacing the additive 0.02.

- [ ] **Step 1: Write the failing tests:** `recompute_all_continues_past_a_failing_library` (the middle one's snippet table is made to fail through a deleted library row mid-run; the others are scored), `a_rank_one_snippet_beats_a_rank_hundred_snippet_in_the_asked_language` (fused scores `1/61` vs `1/160` with the language only on the second: first wins; with scores within 10 % the language match wins), `a_root_conf_py_does_not_make_test_txt_files_rst` (fixture repo: root `conf.py` with `source_suffix = ['.rst', '.txt']`, `docs/index.txt` reST-like, `tests/data/notes.txt` plain: only `docs/**` is parsed), `recover_does_not_wait_for_an_idle_queue` (see Step 3).
- [ ] **Step 2: Run** `cargo test --test m4_deferred` — Expected: FAIL.
- [ ] **Step 3: Implement.** `workflow:recover` gate (m4 L8): first write a test that runs `workflow:recover` with a run whose wake-up job is still queued and asserts no duplicate advance (M4's `19dab7e` made recover duplicate-safe). If it passes, delete the `indexing_queue_idle` gate in `src/console/mod.rs`; if it duplicates, keep the gate and instead alert on overdue runs (Task 19's `context9_runs_overdue`) and record the choice as accepted in the ledger. The `conf.py` root rule: a root-level `conf.py` applies `.txt` only under its `source_suffix` directories (`docs/`, `doc/` or the directory holding the `index.txt`/`contents.txt` it names). Language boost: multiplicative as above.
- [ ] **Step 4: Eval.** Run the eval per `docs/eval/README.md` (`scripts/eval-stack.sh up` on its own ports) and append a row to `docs/eval/RESULTS.md`: hit@5 and MRR on the holdout split lose at most 0.01 against the previous row (the M4 eval rule). If the eval corpus cannot run in your session, say so in the commit body and leave the row for Task 24's VM, where it must run before the milestone closes.
- [ ] **Step 5: Run** `cargo test --test m4_deferred --test rank --test trust --test ingest_rst_text --test retrieval` — Expected: PASS.
- [ ] **Step 6: Commit** one commit per finding, `fix(trust): …`, `fix(workflow): …`, `fix(retrieval): …`, `fix(ingest): …`.

**Done when:** four tests green, the eval row (or its explicit deferral) is in `RESULTS.md`, and the ledger rows are updated in `docs/m5/REVIEW-LEDGER.md` (create it by copying the table above and filling the "Fixed in" column as tasks land).

---

### Task 6: GitHub login, with nothing but an id and a login

**Files:**
- Create: `database/migrations/2026_12_30_100000_users_for_github.rs`, `src/social.rs`, `src/http/handlers/auth.rs`, `tests/auth_github.rs`
- Modify: `src/models/user.rs`, `src/app.rs` (`app.social().extend("github", …)`, auth guard), `src/routes/web.rs`, `src/lib.rs`, `.env.example`

**Interfaces:**
- Produces: table `users` becomes `id, github_id bigint unique, login text, github_created_at timestamp, remember_token, created_at, updated_at` (forward migration; no real users exist yet, so it drops `name`, `email`, `email_verified_at`, `password`; check with `select count(*) from users` in the migration's test and fail loudly if rows exist). `User { id: u64, github_id: i64, login: String, remember_token: Option<RememberToken>, … }` deriving `Authenticatable` as `authentication.md` shows; if the derive insists on a `password` field, keep `password: Option<PasswordHash>` nullable and never set. `social::GitHub` implementing `social::Driver` (`authorize_url` `https://github.com/login/oauth/authorize`, `token_url` `https://github.com/login/oauth/access_token`, `scopes() -> &[]`, `user()` reads `https://api.github.com/user` with `tokens.access_token()` and maps `id`, `login`; `raw` keeps only `created_at`). `GET /auth/github/redirect`, `GET /auth/github/callback`, `POST /logout`. `handlers::auth::callback` upserts by `github_id` (login refreshed on each login) and calls `auth.login(&user).remember(false)`.
- Consumes: Task 1's shell (redirect target `/account`).

- [ ] **Step 1: Write the failing tests** with `social::fake()` (read `social-login.md` "Testing"): `login_creates_a_user_with_only_id_and_login` (fake user with a name, a verified email and an avatar: the `users` row has `github_id` and `login`, and `information_schema.columns` for `users` has no `email`, `name`, `avatar` column), `a_returning_login_updates_the_login` (same id, new nickname: one row), `denied_goes_home_with_a_message`, `no_token_is_stored` (the row and the session store contain no access token; assert on `sessions` payload), `a_new_account_is_marked_too_young_for_keys_until_30_days` (fake `raw` `created_at` 5 days ago stores `github_created_at`; a column `github_created_at timestamp` is added — it is the account's age, not personal data beyond the id), `logout_ends_the_session`, `the_driver_requests_no_scopes` (a unit test on `GitHub::scopes()` is empty and the redirect URL has no `scope=` or `scope=` is empty).
- [ ] **Step 2: Run** `cargo test --test auth_github` — Expected: FAIL.
- [ ] **Step 3: Implement.** Registering the driver under `github` replaces the built-in (`social-login.md`, "Adding providers"). Env `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GITHUB_REDIRECT_URI` (`https://<host>/auth/github/callback`); the routes 404 until both are set (framework behaviour). Session cookie flags come from `session.md` (`SESSION_SECURE_COOKIE=true`, `SESSION_SAME_SITE=lax`).
- [ ] **Step 4: Run** `cargo test --test auth_github` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(auth): sign in with GitHub, keeping only the id and the login`.

**Done when:** tests pass and `\d users` in a migrated test database shows exactly the columns above.

---

### Task 7: Free API keys

**Files:**
- Create: `database/migrations/2026_12_30_110000_create_api_keys.rs`, `src/models/api_key.rs`, `src/http/guards.rs`, `src/http/handlers/account.rs`, `tests/api_keys.rs`
- Modify: `src/models/mod.rs`, `src/routes/api.rs`, `src/routes/mcp.rs`, `src/routes/web.rs`

**Interfaces:**
- Produces: table `api_keys(id, user_id, prefix char(8), key_hash char(64) unique, name text null, last_used_at, revoked_at, created_at)`. `keys::issue(user: &User, name: Option<&str>) -> laravel::Result<(String, ApiKey)>` returning the plaintext once; errors `KeyError::TooMany` (3 active), `KeyError::AccountTooYoung`. `keys::revoke(user_id: u64, key_id: u64) -> laravel::Result<bool>`. `ApiKeys` (`RequestGuard`, `type User = User`) reading `request.bearer_token()`: no token or a token without the `ctx9sk-` prefix → `Ok(None)`; a `ctx9sk-` token whose hash is unknown or revoked → `Err(abort(401).with_header("WWW-Authenticate", "Bearer"))`. The authenticated key's id is put in request extensions as `KeyId(u64)`. `POST /account/keys` (session, returns the plaintext through a flash prop shown once), `DELETE /account/keys/{id}`. Every `/api/v2/libs/search`, `/api/v2/context`, `/api/v2/feedback` and `/mcp` route gets `Authenticate::via::<ApiKeys>().optional()`.
- Consumes: Task 6's `User`.

- [ ] **Step 1: Write the failing tests:** `a_key_is_stored_only_as_a_hash` (the `api_keys` row has no plaintext; `key_hash == sha256(plaintext)`), `the_plaintext_is_shown_once` (the account page props after creation contain it; a second `GET /account` does not), `at_most_three_active_keys`, `a_revoked_key_answers_401_with_a_bearer_challenge`, `an_unknown_ctx9sk_key_answers_401`, `a_bearer_without_the_prefix_is_anonymous` (so the upstream client's own `CONTEXT7_API_KEY` env, if a user sets one, still works anonymously), `keys_work_on_mcp_and_api`, `last_used_at_is_written_at_most_hourly`, `a_young_github_account_cannot_make_a_key`, `no_key_text_in_logs_or_errors` (capture `tracing` output for the 401 path; neither the presented token nor any 8-character prefix of it appears), `another_users_key_cannot_be_revoked` (404).
- [ ] **Step 2: Run** `cargo test --test api_keys` — Expected: FAIL.
- [ ] **Step 3: Implement.** 32 bytes from the framework's random helper (see `encryption.md` or `strings.md` for a CSPRNG helper; otherwise `rand`'s `OsRng` is already a transitive dependency, check `cargo tree -i rand` before adding anything), base64url without padding, `ctx9sk-` prefix; `sha2` and `hex` are in `Cargo.toml`. Guard per `authentication.md` "Stateless authentication"; lookups by hash use an index.
- [ ] **Step 4: Run** `cargo test --test api_keys --test api --test mcp_tools` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(auth): free API keys, hashed at rest, shown once, revocable`.

**Done when:** tests pass and `CONTRACT.md` has an "Authentication" section (anonymous reads work; `Authorization: Bearer ctx9sk-…` raises limits; 401 on a bad `ctx9sk-` key).

---

### Task 8: Limits by caller class, and ceilings keys cannot lift

Fixes od L6 (IPv6 flood half), decision 4, brief item 2.

**Files:**
- Create: `src/config/limits.rs`, `src/http/middleware/throttle.rs`, `tests/limits.rs`
- Modify: `src/routes/api.rs`, `src/routes/mcp.rs`, `src/ondemand/request.rs` (`spend_quota`), `src/config/ondemand.rs`, `src/http/handlers/mod.rs` (429 text unchanged), `.env.example`, `docs/CONTRACT.md` ("Limits"), `docs/QUICKSTART.md`

**Interfaces:**
- Produces: `Limits { anon_per_minute: 60, key_per_minute: 600, ondemand_key_per_hour: 30, ondemand_daily_global: 300, submissions_per_day: 5, reports_per_day: 5 }` from env `LIMIT_ANON_PER_MINUTE`, `LIMIT_KEY_PER_MINUTE`, `ONDEMAND_PER_KEY_PER_HOUR`, `ONDEMAND_GLOBAL_PER_DAY`, `LIMIT_SUBMISSIONS_PER_DAY`, `LIMIT_REPORTS_PER_DAY`. `#[middleware] async fn throttle_api(request, next) -> laravel::Result<Response>`: keyed → `Throttle::per_minute(key_per_minute).by(format!("key:{id}")).bucket(route_bucket)`, anonymous → `Throttle::per_minute(anon_per_minute).bucket(route_bucket)` counted by client network (the docs' own pattern, `rate-limiting.md`). A route's bucket is its name (`search`, `context`, `mcp`, `feedback`). `ondemand::request::spend_quota` charges the caller's key when `KeyId` is present (limit `ondemand_key_per_hour`) else the network (`per_ip_per_hour`), always the global hourly **and** daily buckets.
- Consumes: Task 2 `client_network()`, Task 7 `KeyId`.

- [ ] **Step 1: Write the failing tests** (`with_ip`, `rate-limiting.md` "Testing"): `anonymous_and_keyed_limits_differ` (61st anonymous call from one network is 429, the 61st call with a key is 200; the 601st is 429), `a_network_cannot_borrow_anothers_quota`, `a_v6_48_is_one_caller` (two /64s in one /48 share the 60), `429_carries_retry_after_and_the_existing_json_shape` (the `tests/fixtures/contract/error_429.json` shape unchanged), `many_keys_do_not_lift_the_global_ondemand_cap` (31 keys each spend 10 lookups: the 61st lookup in the hour is `Throttled` and the 301st in the day likewise), `a_key_spends_its_own_ondemand_quota_not_its_networks` (key exhausted at 30/h; the same network anonymous still has its 10), `unauthenticated_mcp_initialize_is_not_throttled_below_the_limit`, `limits_are_documented` (CONTRACT.md contains the numbers; test greps the defaults).
- [ ] **Step 2: Run** `cargo test --test limits` — Expected: FAIL.
- [ ] **Step 3: Implement** the section and middleware; replace the three route-level `Throttle::per_minute(60)` calls.
- [ ] **Step 4: Run** `cargo test --test limits --test api --test feedback --test ondemand_request --test mcp_tools` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(limits): a key raises the per-minute limit and spends its own on-demand quota; global hourly and daily ceilings hold for everyone`.

**Done when:** tests pass; a keyed and an anonymous request in `docs/CONTRACT.md` examples show `X-RateLimit-Limit` 600 and 60.

---

### Task 9: Submission, validated as on-demand validates

**Files:**
- Create: `database/migrations/2026_12_30_120000_create_submissions.rs`, `src/models/submission.rs`, `src/submissions/mod.rs`, `src/submissions/validate.rs`, `src/http/handlers/submissions.rs`, `tests/submissions.rs`
- Modify: `src/ondemand/request.rs` (export `precheck` and `add` for reuse as `pub(crate)`), `src/ondemand/policy.rs`, `src/routes/api.rs`, `src/routes/web.rs`, `src/models/mod.rs`

**Interfaces:**
- Produces: table `submissions(id, user_id, repo_url, slug, state, reason null, library_id null, reviewed_by null, reviewed_at null, created_at)` with `state` in `queued | pending_review | approved | rejected | indexed | failed` and a unique index on `(slug)` where state is open (`queued`, `pending_review`, `approved`). `submissions::submit(user: &User, repo_url: &str) -> laravel::Result<Submitted>`, `enum Submitted { Queued { slug }, PendingReview { slug }, Existing { slug }, Rejected { reason }, Throttled { retry_after_seconds } }`. Rule: normalize with `ondemand::name`/`register::parse_repo`; host and slug policy through `policy::host_allowed` / `policy::slug_allowed`; existing library → `Existing`; a repository a registry names (`source::registry_names_repo(url) -> Option<FoundVia>`, new, reusing `registry.rs`) → run `precheck` with the star floor and `add(...)` exactly as on-demand, `FoundVia::Registry`; otherwise run `precheck` with the star floor **waived** (licence, public, size still enforced) and store `pending_review`. `POST /api/v2/submissions` `{ "repoUrl": "…" }` (session or key), 202 for `Queued`/`PendingReview`, 200 `Existing`, 422 `Rejected`; `GET /api/v2/submissions` the caller's own, newest first, max 50.
- Consumes: Tasks 4 (caps and queue), 6, 7, 8 (`submissions_per_day`).

- [ ] **Step 1: Write the failing tests** (HTTP feature tests with `http::fake` for GitHub and registries, `queue::fake`): `a_registry_named_repo_is_queued_like_an_on_demand_lookup` (the library row, one `ondemand` job, `found_via = registry`), `an_unnamed_repo_waits_for_the_operator` (state `pending_review`, no library row, no job), `a_private_repo_is_rejected_with_the_same_text_as_on_demand`, `a_non_osi_licence_is_rejected`, `an_unallowed_host_is_rejected`, `a_5gb_repo_is_rejected_before_any_clone` (no `git` process spawned: assert through the process fake), `a_duplicate_of_an_existing_library_answers_existing`, `a_duplicate_open_submission_answers_the_same_row`, `a_rejected_repo_is_not_retried_for_30_days`, `five_a_day_per_user` (6th is `Throttled`), `an_anonymous_submit_is_401`, `the_global_pending_review_queue_is_capped_at_200` (201st answers 503 busy), `the_submit_never_runs_a_clone_inline` (handler returns in under the resolve timeout with the process fake asserting nothing ran).
- [ ] **Step 2: Run** `cargo test --test submissions` — Expected: FAIL.
- [ ] **Step 3: Implement.** Keep one validation path: `submissions::validate` calls `ondemand::request::precheck` and `policy`; it must not copy their rules. Read `validation.md` for the typed body (`Valid<T>`), `repoUrl` ≤ 300 characters.
- [ ] **Step 4: Run** `cargo test --test submissions --test ondemand_request --test api_repos` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(submissions): a logged-in user submits a repository; the registries' picks queue like on-demand, the rest wait for the operator`.

**Done when:** tests pass and the submit rules table in `docs/QUICKSTART.md` ("Submitting a library") matches the tests' names.

---

### Task 10: Moderation, takedown, reports, and the threat model

**Files:**
- Create: `database/migrations/2026_12_30_130000_create_moderation.rs` (`reports`, `takedowns`, `library_flags`), `src/models/{report,takedown}.rs`, `src/submissions/review.rs`, `src/safety/screen.rs`, `src/http/handlers/admin.rs` (JSON actions; pages are Task 14), `tests/moderation.rs`, `tests/safety_screen.rs`, `docs/SECURITY-MODEL.md`, `docs/TAKEDOWN.md`
- Modify: `src/ingest/pipeline.rs` (screen at snippet write), `src/ondemand/request.rs` (a takedown blocks re-adding), `src/http/guards.rs` (`operator` middleware), `src/routes/web.rs`, `src/routes/api.rs`

**Interfaces:**
- Produces: `review::approve(operator: &User, submission_id: u64) -> laravel::Result<()>` (re-runs `precheck` with the star floor waived, registers with `FoundVia::Search`-class provenance 0.4 and queues on `ondemand`), `review::reject(operator, id, reason: &str)`, `review::disallow(operator, slug: &str, reason: &str)`, `review::takedown(operator, slug: &str, reason: &str, requested_by: &str)` (calls `pipeline::withdraw`, which already deletes documents and marks `Disallowed`; adds a `takedowns` row keyed by slug **and** by repo URL, so a later lookup of the name or ID answers `Rejected "removed at the owner's request"` for ever, and clears nothing else). `guards::operator` middleware: session user's `github_id` in `OPERATOR_GITHUB_IDS`, read per request (removal takes effect at once), else 403. `POST /api/v2/reports {slug, reason: abuse|licence|private|injection|other, text ≤ 1000}` (session; 5/day). `safety::screen(text: &str) -> Screened { text: String, flags: Vec<Flag> }` strips C0/C1 controls except `\n\t`, zero-width and bidi-override characters (U+200B–200F, U+202A–202E, U+2066–2069), and flags (does not remove) imperative-to-agent patterns (`ignore (all|any|previous) instructions`, `system prompt`, `you are now`, `<|im_start|>`, tool-call XML such as `<tool_use`, `curl … | sh`); flags are counted per library in `library_flags(library_id, kind, count)`.
- Consumes: Task 9, Task 7 guards.

- [ ] **Step 1: Write the failing tests.** `tests/moderation.rs`: `approve_queues_the_library_and_waives_only_the_star_floor` (a 5-star repo approved is indexed; the same repo with no licence is still refused at approval), `reject_records_a_reason_and_blocks_the_slug_for_30_days`, `disallow_ends_serving_at_once` (resolve and context answer not found; cached answers for it are unreachable because Task 15's key includes generation and the version is withdrawn, asserted again in Task 15), `takedown_survives_a_reindex_request` (webhook, `/v2/refresh`, an on-demand lookup by name and by ID, a new submission: none revives it), `a_non_operator_gets_403_on_every_action`, `removing_an_operator_from_the_env_takes_effect_on_the_next_request`, `a_report_is_stored_and_listed_for_the_operator`, `report_text_is_capped_and_controls_are_stripped`. `tests/safety_screen.rs`: `bidi_and_zero_width_characters_are_removed`, `an_injection_phrase_is_flagged_not_removed`, `an_ordinary_security_tutorial_is_flagged_but_still_served` (documentation about prompt injection is legitimate; flagged count increases, text intact), `a_10k_character_line_is_not_quadratic` (finishes under 50 ms), `the_pipeline_stores_the_screened_text` (a fixture repo with a RTL override in a heading: the snippet title has none).
- [ ] **Step 2: Run** `cargo test --test moderation --test safety_screen` — Expected: FAIL.
- [ ] **Step 3: Implement.** The screen runs at snippet write in `pipeline.rs`, so everything served is already clean; it never fails a run. `docs/SECURITY-MODEL.md` (threat model, required by T33): assets, attackers (anonymous caller, malicious package owner, malicious repository content, a submitter, a leaked key, a compromised box), per attacker the paths in the code and the control that holds (link tests by name), the accepted risks R1–R5 with the signal that ends each, the fetch/crawl safety recap from PLAN §5 (hooks off, no submodules, `GIT_TERMINAL_PROMPT=0`, SSRF guard, caps), and "what an operator does when a takedown arrives" in six steps. `docs/TAKEDOWN.md` is the policy text the `/takedown` page shows (Task 11): who may ask (the owner or an authorised agent, in a GitHub issue on the project's repository or by a report), what is removed (the library, its snippets, its cached answers), how fast (acknowledged in 3 days, removed in 7; urgent security or legal reports sooner), what happens next (the slug and repository URL are never re-indexed), and a counter-notice sentence. No email address is collected anywhere.
- [ ] **Step 4: Run** the two files plus `cargo test --test ingest_git --test webhooks --test api_refresh` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(moderation): approve, reject, disallow and takedown, reports, a screen for what reaches agents, and the threat model`.

**Done when:** tests pass, `docs/SECURITY-MODEL.md` lists each rejection reason with its test name, and the ledger's L10 row points at `ONDEMAND_LLMSTXT`.

---

### Task 11: Home page, takedown policy, layout and the page conventions

**Files:**
- Create: `resources/js/layouts/Site.tsx`, `resources/js/components/{Search,TrustBadge,StatusPill,InstallSnippet,Flash}.tsx`, `resources/js/pages/{Home,Takedown,About}.tsx`, `src/http/handlers/pages.rs`, `tests/web_pages.rs`
- Modify: `resources/js/app.tsx`, `src/routes/web.rs`, `src/http/middleware/handle_inertia_requests.rs` (shared props `auth: { login } | null`, `flash`), `resources/css/app.css`

**Interfaces:**
- Produces: shared Inertia props `auth: { login: string, operator: bool } | null`, `flash: { status?: string, newKey?: string }`. Pages `Home` (props `{ stats: { libraries: u64, snippets: u64 }, clients: [{ name, config }] }`, search box that GETs `/libraries?q=`, install snippets for Claude Code, Cursor, VS Code, Codex, Gemini CLI built from `APP_URL` + `/mcp` with and without a key), `Takedown` (props `{ policy: String }` read from `docs/TAKEDOWN.md` at build time through `include_str!`), `About` (what it is, licence MIT, OSI-only sources, free forever, how limits work, GitHub login optional). Design: follow the `impeccable` skill's guidance for a quiet, readable, keyboard-accessible layout; light and dark via `prefers-color-scheme`; one accent colour; system fonts or the two self-hosted ones from Task 1; every interactive element has a visible focus ring; contrast AA.
- Consumes: Task 1 shell, Task 6 `auth`.

- [ ] **Step 1: Write the failing tests** (`assert_inertia`, `inertia.md` "Testing"): `home_has_stats_and_client_snippets`, `takedown_page_shows_the_policy_text` (props contain the first heading of `docs/TAKEDOWN.md`), `shared_props_hide_everything_but_the_login` (a signed-in user's `auth` has exactly `login` and `operator`), `home_is_cacheable` (`Cache-Control: public, max-age=60` for anonymous; none when a session exists), `pages_have_titles_and_a_description` (`head.md`; every page sets a title).
- [ ] **Step 2: Run** `cargo test --test web_pages && npm run types:check` — Expected: FAIL.
- [ ] **Step 3: Implement** the pages and handlers; counts come from one `SELECT count(*)` pair cached 5 minutes.
- [ ] **Step 4: Run** `cargo test --test web_pages --test web_shell && npm run types:check && npm run check && npm run build` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): home, about and the published takedown policy`.

**Done when:** tests and the three npm commands pass; screenshots of Home in light and dark are saved to `/tmp/context9-m5-shots/` (browser via the `agent-tool-cli` skill if available) and one is linked from the commit body.

---

### Task 12: Library search and detail pages

**Files:**
- Create: `resources/js/pages/Libraries/{Index,Show}.tsx`, `src/http/handlers/libraries.rs`, add to `tests/web_pages.rs`
- Modify: `src/routes/web.rs`, `src/retrieval/resolve.rs` (a `pub async fn library_page(slug: &str) -> laravel::Result<Option<LibraryPage>>`)

**Interfaces:**
- Produces: `GET /libraries?q=` → `Libraries/Index` `{ q, results: [{ id, title, description, snippets, trust, reputation: "High"|"Medium"|"Low"|"Unknown", lastIndexedAt, status }] }` from `resolve_libraries` (read-only: **never** starts an on-demand lookup from the website; the page says "not found, submit it" with a link). `GET /libraries/{slug:.*}` → `Libraries/Show` `{ library: { id, title, description, repoUrl, license, stars, trust, reputation, state }, versions: [{ name, isDefault, snippets, state, lastIndexedAt, generation }], run: { state, lastError: sanitized one line | null, startedAt } | null, help: { contextJson: "docs/CONTRACT.md#…" } }`. The last error goes through `status::reason` (already sanitized); no raw log, path or clone URL with credentials.
- Consumes: Task 11 layout; the `status::status_of` function.

- [ ] **Step 1: Write the failing tests:** `search_lists_the_matching_libraries_in_resolve_order`, `search_never_triggers_an_on_demand_lookup` (registry and GitHub fakes receive zero requests), `a_library_page_shows_versions_trust_last_indexed_and_status`, `a_failed_run_shows_a_one_line_reason_without_paths`, `a_disallowed_library_page_is_a_404_with_the_takedown_text_only` (no title, no snippets: nothing of the removed library), `a_slug_with_a_host_and_tilde_routes` (`/libraries/gitlab.com/acme~widget`), `hostile_text_is_data_not_markup` (a title `<img onerror=…>` reaches the page only as a prop string; React escapes; assert the HTML response has no unescaped `<img`), `pagination_caps_results_at_50`.
- [ ] **Step 2: Run** `cargo test --test web_pages libraries` — Expected: FAIL.
- [ ] **Step 3: Implement** handlers and pages (`inertia-frontend` skill: typed props, `Link`, `Head`).
- [ ] **Step 4: Run** `cargo test --test web_pages && npm run types:check && npm run check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): library search and library pages with versions, trust, last indexed and run status`.

**Done when:** tests pass and the pages are reachable from the demo-seeded data in your own `npm run dev` session (note the check in the commit body; do not use the demo stack's database).

---

### Task 13: Account and keys page, operator guard for pages

**Files:**
- Create: `resources/js/pages/Account.tsx`, `resources/js/pages/Login.tsx`, add to `tests/web_pages.rs`, `tests/auth_github.rs`
- Modify: `src/http/handlers/account.rs`, `src/routes/web.rs`

**Interfaces:**
- Produces: `GET /login` (one button to `/auth/github/redirect`, explains "we keep your GitHub id and login, nothing else"), `GET /account` (props `{ login, keys: [{ id, prefix, name, createdAt, lastUsedAt, revoked }], submissions: [...], canMakeKeys, mayMakeKeysAt }`), `POST /account/keys`, `DELETE /account/keys/{id}`, `POST /account/delete` (deletes the user, their keys and detaches submissions; a privacy requirement). Web state-changing routes use the framework CSRF protection (`csrf.md`); a POST without a token is rejected.
- Consumes: Tasks 6, 7, 11.

- [ ] **Step 1: Write the failing tests:** `guests_are_sent_to_login`, `account_lists_only_my_keys`, `a_post_without_a_csrf_token_is_419`, `the_new_key_is_shown_once_in_flash_only`, `deleting_my_account_removes_keys_and_login` (api key then answers 401), `the_session_cookie_is_httponly_secure_and_lax`.
- [ ] **Step 2: Run** `cargo test --test web_pages account` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --test web_pages --test api_keys && npm run types:check && npm run check` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): sign-in page, account page with keys, and account deletion`.

**Done when:** tests pass.

---

### Task 14: Submit form, moderation queue and operator status pages

**Files:**
- Create: `resources/js/pages/Submit.tsx`, `resources/js/pages/Admin/{Queue,Status}.tsx`, `resources/js/pages/Report.tsx`, add to `tests/web_pages.rs`, `tests/moderation.rs`
- Modify: `src/http/handlers/{submissions,admin}.rs`, `src/routes/web.rs`

**Interfaces:**
- Produces: `GET /submit` (auth; props `{ remainingToday }`; posts to `POST /submit` which calls `submissions::submit` and redirects with a flash), `GET /libraries/{slug}/report` (`Report`), `GET /admin/queue` (operator; props `{ pending: [{ id, repoUrl, submitter, stars, license, flags, createdAt }], reports: [...], recent: [...] }` with `approve`/`reject`/`disallow`/`takedown` as `POST /admin/submissions/{id}/approve|reject`, `POST /admin/libraries/{slug}/disallow|takedown`, each a CSRF-checked form with a required reason), `GET /admin/status` (operator; props from Task 19's `ops::snapshot()`: queue depth, runs by state, oldest queued age, failed runs in 24 h with their sanitized reason, GitHub rate remaining, shed state).
- Consumes: Tasks 9, 10, 13; Task 19's snapshot (stub it as a function returning zeros until Task 19, then wire).

- [ ] **Step 1: Write the failing tests:** `submit_form_shows_remaining_quota`, `submitting_redirects_with_the_outcome_text` (queued, waiting for review, existing, rejected with reason), `queue_page_is_operator_only` (anonymous → login redirect, non-operator → 403), `approve_reject_disallow_takedown_work_through_the_forms` (each leaves the DB state of Task 10's tests), `an_action_without_a_reason_is_422`, `a_flagged_library_shows_its_flag_count`, `the_status_page_is_operator_only`.
- [ ] **Step 2: Run** `cargo test --test web_pages --test moderation` — Expected: FAIL.
- [ ] **Step 3: Implement.** Reasons are required free text ≤ 500 characters, stored on the row; the page never renders a submitter's text as HTML.
- [ ] **Step 4: Run** the two files plus `npm run types:check && npm run check && npm run build` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(web): the submit form, the moderation queue and the operator status page`.

**Done when:** tests pass; a walkthrough from submit to approve to indexed is recorded as a feature test named `submission_to_served_library`.

---

### Task 15: The response cache

**Files:**
- Create: `src/retrieval/cache.rs`, `tests/cache_response.rs`
- Modify: `src/http/handlers/context.rs`, `src/http/handlers/libs.rs`, `src/retrieval/search.rs` (`served_library` exposes `(version_id, generation)`), `src/config/limits.rs`, `docs/CONTRACT.md` ("Caching")

**Interfaces:**
- Produces: `cache::key(slug: &str, version_id: u64, generation: i32, query: &str, language: Option<&str>, kind: &str, budget: u32) -> String` (the key of decision 6; the query is lowercased and whitespace-collapsed before hashing). `cache::lookup(key) -> laravel::Result<Option<Cached>>`, `cache::store(key, &Cached)` with `Cached { body: Vec<u8>, content_type: String, etag: String }`, TTL `CACHE_RESPONSE_SECONDS` (default 3600), bounded by `CACHE_RESPONSE_MAX_ENTRIES` (default 5000; the memory store is checked, see Step 3). Handlers resolve the served version first, check the cache, and only then embed. Search responses: key `search:{sha256(libraryName|query)}:{resolve_epoch}` where `resolve_epoch` is the max `updated_at` over libraries, cached 60 s only (a short TTL instead of an invalidation scheme).
- Consumes: Task 8 (throttle runs before the cache: a hit still costs a request token).

- [ ] **Step 1: Write the failing tests** (`cache.md` "Testing"; count embedding calls through the AI fake): `the_second_identical_query_is_a_hit_and_embeds_nothing`, `a_reindex_changes_the_key` (generation bump: next call is a miss), `a_disallowed_or_taken_down_library_is_never_served_from_cache` (cached, then `review::takedown`: 404), `202_429_503_and_404_are_never_stored`, `an_on_demand_lookup_is_never_cached`, `if_none_match_answers_304_without_a_body`, `a_different_language_or_version_or_type_is_a_different_key`, `query_case_and_whitespace_share_a_key`, `a_hit_still_spends_the_throttle_token`, `the_store_is_bounded` (insert 5,001 distinct queries: the first is gone or the count never exceeds the cap), `cache_headers_are_public_and_short` (`Cache-Control: public, max-age=300, stale-while-revalidate=3600`; none on 202/429).
- [ ] **Step 2: Run** `cargo test --test cache_response` — Expected: FAIL.
- [ ] **Step 3: Implement.** First check `cache.md` and the memory store's bounds: if the framework's `memory` store is unbounded, store in the default (`database`) store instead, with the TTL, and write down the per-request cost in the Task 16 load test. Choose with the load test's numbers and record the choice in `docs/m5/LOADTEST.md`. Hit/miss counters go to Task 19's registry (`metrics::CACHE_HIT`, `CACHE_MISS`, declared here as `pub static … AtomicU64` in `src/observability/metrics.rs` if Task 19 has not landed; create the file with just those).
- [ ] **Step 4: Run** `cargo test --test cache_response --test api_v2 --test retrieval` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(cache): answers are cached by library, generation and query before any embedding, with ETags`.

**Done when:** tests pass; `/api/v2/context` repeated 100 times in a test shows 1 embedding call.

---

### Task 16: Shed quality before access

**Files:**
- Create: `src/retrieval/shed.rs`, `scripts/loadtest.sh`, `tests/shed.rs`, `docs/m5/LOADTEST.md`
- Modify: `src/retrieval/search.rs` (the lexical path is entered on `Shed::Lexical`), `src/http/handlers/context.rs`, `src/http/middleware/mod.rs` (`inflight_gate`), `src/config/limits.rs`

**Interfaces:**
- Produces: `shed::embed_permit() -> Option<EmbedPermit>` (a `tokio::sync::Semaphore` of `SHED_EMBED_PERMITS`, default 2, `try_acquire` — never waits), `shed::record_embed(duration: Duration)` (ring of the last 20; `shed::embed_p95() -> Option<Duration>`), `shed::mode() -> Mode { Normal, Lexical }` (Lexical when no permit is free or p95 > `SHED_EMBED_P95_MS`, with a 30-second recovery so it does not flap), `inflight_gate` middleware: above `SHED_MAX_INFLIGHT` (64) an anonymous request is `503` + `Retry-After: 5`, a keyed one passes up to `2 *`. Responses served lexically carry `X-Context9-Degraded: lexical` and are **not** cached under the normal key (they use a `degraded:` key prefix with a 60 s TTL).
- Consumes: Tasks 8, 15; the M4 full-text path in `retrieval::search`.

- [ ] **Step 1: Write the failing tests:** `with_no_free_permit_the_answer_is_lexical_and_marked` (hold both permits; `GET /api/v2/context` is 200, has the header, and the AI fake got no embedding call), `a_slow_embedder_flips_to_lexical_and_recovers` (inject 20 durations of 9 s: lexical; after the recovery window with fast ones: normal; use `laravel::time` fakes), `cache_hits_are_served_in_every_mode`, `anonymous_503_comes_before_keyed_503` (fill the gate to 65: anonymous 503, key 200; to 129: key 503), `degraded_answers_are_never_stored_as_normal`, `the_order_is_cache_then_lexical_then_503_then_429` (a test that raises load stepwise with a fake clock and asserts the first status each class sees).
- [ ] **Step 2: Run** `cargo test --test shed` — Expected: FAIL.
- [ ] **Step 3: Implement.** The permit is taken only around the embedding call, never around the database; drop on timeout. `scripts/loadtest.sh` (uses `oha` in Docker, `ghcr.io/hatoo/oha`, against the rehearsal stack of Task 23 or a local server): scenarios `warm` (50 distinct queries × 20 repeats), `cold` (all distinct), `embedder-stalled` (pause the Ollama container), and `flood` (anonymous from one network, then many networks via `X-Forwarded-For` through Caddy); writes `docs/m5/LOADTEST.md` tables: requests/s, hit rate, p50/p95/p99, count by status and degraded header per scenario.
- [ ] **Step 4: Run** `cargo test --test shed --test cache_response` — Expected: PASS. The load test itself runs in Task 23.
- [ ] **Step 5: Commit** `feat(shed): under load answers go lexical first, then anonymous callers get 503, then 429`.

**Done when:** tests pass; `docs/m5/LOADTEST.md` has the method section and placeholder tables Task 23 fills (marked `TODO(task 23)` so the gap is visible).

---

### Task 17: Structured logs that hold no secrets

**Files:**
- Create: `src/observability/mod.rs`, `tests/observability.rs`
- Modify: `src/app.rs` (`with_logging`), `src/http/middleware/mod.rs` (`access_log`), `.env.example`, `docs/ops/RUNBOOK.md` stub

**Interfaces:**
- Produces: production default `LOG_FORMAT=json` and `LOG_LEVEL=info` (`logging.md` "Formats"); `#[middleware] async fn access_log(request, next)` writing one `tracing::info!(target: "access", route, status, duration_ms, key = bool, cache = hit|miss|none, degraded = bool, client_net)` per request, where `route` is the route template (not the path) and `client_net` is the /32 or /48 network, **never** the query string, the body, `Authorization`, cookies or the full address. Log retention is the container runtime's: `deploy/compose.prod.yaml` sets `json-file` with `max-size: 20m`, `max-file: 5` (Task 20).
- Consumes: Tasks 2, 7, 15, 16 fields (use what exists; the rest log `none`).

- [ ] **Step 1: Write the failing tests** (capture the subscriber output): `an_access_line_has_route_status_duration_and_network`, `the_query_text_never_appears` (a request with `?query=secret-words` and a body: neither is in any line), `the_authorization_header_never_appears` (including on 401), `the_full_ip_never_appears` (`203.0.113.9` is not in output, `203.0.113.0/24`-style or `/32` network string is), `a_panic_is_logged_with_a_request_id_and_no_body`, `json_lines_parse` (each captured line is valid JSON with `level`, `message`, `request.id`).
- [ ] **Step 2: Run** `cargo test --test observability` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --test observability` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(observability): one JSON access line per request, with nothing a caller typed`.

**Done when:** tests pass.

---

### Task 18: Health and readiness

**Files:**
- Create: `src/http/handlers/ops.rs`, add to `tests/observability.rs`
- Modify: `src/app.rs` (`.health("/up")` stays), `src/routes/web.rs`

**Interfaces:**
- Produces: `GET /up` unchanged (liveness, framework). `GET /ready` → 200 `{ "ready": true, "checks": {...} }` or 503 with the failing checks: `database` (a `select 1` within 1 s), `migrations` (no pending), `embedder` (a 1-token embedding within 2 s; **failure is a degraded 200** `{"ready": true, "degraded": ["embedder"]}` because lexical answers still work), `github_token` (present when on-demand is on), `queue` (jobs table reachable). No secrets or hostnames in the body. Not throttled, not cached.
- Consumes: Tasks 3, 16.

- [ ] **Step 1: Write the failing tests:** `ready_is_200_when_everything_works`, `ready_is_503_when_the_database_is_down`, `a_down_embedder_is_degraded_not_unready`, `ready_body_has_no_secret_or_host`, `ready_is_cheap` (≤ 3 queries).
- [ ] **Step 2: Run** `cargo test --test observability ready` — Expected: FAIL.
- [ ] **Step 3: Implement.** Compose healthchecks (Task 20) use `/up` for the server and `/ready` for Caddy's `health_uri`.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** `feat(ops): readiness that tells a dead database from a slow embedder`.

**Done when:** tests pass.

---

### Task 19: Metrics, alerts the operator can see, optional error reporting

**Files:**
- Create: `src/observability/metrics.rs`, `src/observability/alerts.rs`, `docs/ops/alerts.yml`, add to `tests/observability.rs`
- Modify: `src/http/handlers/ops.rs` (`GET /metrics`), `src/console/ops.rs` (`alerts:check`), `src/console/mod.rs` (schedule every 5 minutes), `src/http/handlers/admin.rs` (wire `ops::snapshot()` into the status page of Task 14), `Cargo.toml` (`[features] sentry = ["dep:sentry", "dep:tracing-subscriber"]`, optional deps), `src/app.rs` (the Sentry layers behind `#[cfg(feature = "sentry")]` and a non-empty `SENTRY_DSN`), `.env.example`, `Dockerfile` (no feature)

**Interfaces:**
- Produces: `ops::snapshot() -> laravel::Result<Snapshot>` `{ queue_depth: {indexing, ondemand, default}, runs: {queued, indexing, error}, oldest_queued_seconds, overdue_runs, failed_last_24h: Vec<{slug, reason}>, github_remaining: Option<u32>, shed: Mode, pending_reviews, trust_failures }` used by `/admin/status`, `/metrics` and `alerts:check`. `GET /metrics` bearer `METRICS_TOKEN` (404 while unset; 401 otherwise wrong) in Prometheus text format: `context9_http_requests_total{route,class}`, `context9_cache_total{result}`, `context9_shed_total{mode}`, `context9_embed_seconds` (a fixed-bucket histogram from the `shed` ring), `context9_queue_depth{queue}`, `context9_runs{state}`, `context9_oldest_queued_seconds`, `context9_runs_overdue`, `context9_github_rate_remaining`, `context9_pending_reviews`, `context9_db_up`. **Labels never include a slug from a request, a query, a key or an address** (route templates and fixed enums only). `alerts::evaluate(snapshot) -> Vec<Alert>` with rules: oldest queued run over 30 minutes; queue depth over `ALERT_QUEUE_DEPTH` (50); any run `error` newer than 24 h and not on-demand-failed-retried; overdue runs > 0 for 15 minutes; GitHub remaining under 200; shed mode `Lexical` for over 10 minutes; `/ready` degraded. `alerts:check` POSTs each new alert once (dedupe in the cache for 6 h) to `ALERT_WEBHOOK_URL` through the http client, with a 5 s timeout, and does nothing when the URL is unset. `sentry` feature: `send_default_pii = false`, `before_send` drops request bodies, headers, cookies and query strings; with no DSN nothing initialises.
- Consumes: Tasks 15–18, 5 (trust failures).

- [ ] **Step 1: Write the failing tests:** `metrics_need_the_token` (404 unset, 401 wrong, 200 right), `metrics_expose_queue_depth_and_run_states` (seed jobs and runs), `metric_labels_never_contain_request_data` (request `/api/v2/context?libraryId=/a/b&query=zzz` with a key: the scrape contains neither `zzz`, nor `/a/b`, nor `ctx9sk`), `an_old_queued_run_raises_the_alert`, `a_failed_run_raises_it_once_per_six_hours` (http fake sees one POST over two `alerts:check` runs), `no_webhook_url_sends_nothing`, `the_status_page_matches_the_snapshot`, `alerts_yml_is_valid_yaml_and_names_only_exported_metrics` (parse the file; every `expr` metric exists in the scrape output).
- [ ] **Step 2: Run** `cargo test --test observability` — Expected: FAIL.
- [ ] **Step 3: Implement.** `cargo build --features sentry` and `cargo clippy --features sentry` must compile; the default build must not contain `sentry` in `cargo tree`.
- [ ] **Step 4: Run** `cargo test --test observability && cargo build --features sentry && cargo tree -e normal | grep -c sentry` — Expected: PASS, build ok, `0` for the default tree (`cargo tree` without the feature).
- [ ] **Step 5: Commit** `feat(observability): a private metrics endpoint, alerts to a webhook and the status page, and optional Sentry`.

**Done when:** tests pass and `docs/ops/alerts.yml` exists with the six rules.

---

### Task 20: The production stack

Fixes od N7.

**Files:**
- Create: `deploy/compose.prod.yaml`, `deploy/Caddyfile`, `deploy/.env.production.example`, `deploy/gen-secrets.sh`, `deploy/check-compose.sh`, `tests/deploy_files.rs`
- Modify: `compose.yaml` (Postgres and Ollama bind `127.0.0.1`), `.gitignore` (`deploy/.env.production`, `deploy/data/`), `docs/DEMO.md` only if it names the old ports

**Interfaces:**
- Produces: services `caddy` (publishes 80 and 443 only), `server`, `worker` (`queue:work --queue=indexing,default --concurrency=2`), `worker-ondemand` (`--queue=ondemand --concurrency=1`), `scheduler`, `migrate` (one-shot), `postgres` (pgvector pg17, tuned for 8 GB: `shared_buffers=1GB`, `effective_cache_size=4GB`, `maintenance_work_mem=512MB`, `max_connections=60`), `embeddings` and `query-embeddings` (Ollama, `OLLAMA_NUM_THREADS=2` each so the index and the query path do not fight, `OLLAMA_KEEP_ALIVE=-1` on the query one), `backup` (Task 21). One internal network `c9` (`internal: true` for everything except `caddy` and the one-shot fetchers); no `ports:` on anything but `caddy`; `mem_limit` and `cpus` on every service summing to at most 8 GB and 4 CPUs; `restart: unless-stopped`; log driver `json-file` 20m × 5; read-only root filesystem for `server`/`worker`/`scheduler` with tmpfs `/tmp` and the ingest volume writable; `TRUSTED_PROXIES` set to the `c9` subnet (`172.30.0.0/24`, fixed in the compose file). `Caddyfile`: site `{$C9_HOST}`, automatic HTTPS (the rehearsal sets `tls internal`), `reverse_proxy server:8000` with `health_uri /ready`, `request_body max_size 1MB`, `encode zstd gzip`, `header Strict-Transport-Security "max-age=31536000"`, `respond /metrics 404` (`/admin/*` is not blocked at the proxy; it sits behind the operator login), timeouts above the app's `SERVER_IDLE_TIMEOUT`, `flush_interval -1` for `/mcp` (streamable HTTP). `gen-secrets.sh` writes `deploy/.env.production` mode 0600 with `APP_KEY` (the framework's key generator command, `laravel key:generate --show`), a random Postgres password, `INGEST_ADMIN_TOKEN`, `INGEST_WEBHOOK_SECRET`, `METRICS_TOKEN`, and empty prompts for `GITHUB_TOKEN`, `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `OPERATOR_GITHUB_IDS`, backup settings; it refuses to overwrite.
- Consumes: Tasks 3, 4, 18, 19.

- [ ] **Step 1: Write the failing test** `tests/deploy_files.rs` (parses the YAML with `serde_yaml`-free `serde_json` after a `docker compose config --format json`, skipped with a message when `docker` is absent; the structural checks also run on the raw YAML text): `only_caddy_publishes_ports`, `every_service_has_limits_and_a_restart_policy`, `no_secret_is_in_the_compose_file_or_the_example` (grep for 20+ character random-looking values and for `password`), `postgres_and_ollama_are_not_reachable_from_outside` (also for the dev `compose.yaml`: every published port starts with `127.0.0.1:`), `the_env_example_matches_config_check` (every variable `config:check` requires is in the example).
- [ ] **Step 2: Run** `cargo test --test deploy_files` — Expected: FAIL.
- [ ] **Step 3: Implement.** `deploy/check-compose.sh` runs `docker compose -f deploy/compose.prod.yaml --env-file deploy/.env.production.example config -q`.
- [ ] **Step 4: Run** `cargo test --test deploy_files && deploy/check-compose.sh` — Expected: PASS.
- [ ] **Step 5: Commit** `feat(deploy): a production compose stack behind Caddy, nothing published but 80 and 443`.

**Done when:** tests pass and `compose.yaml` no longer publishes 5432 or 11434 on every interface (the demo stack running from it is not restarted; the change takes effect on its next `up` — note that in the commit body and in `docs/DEMO.md`).

---

### Task 21: Backups and the restore drill

**Files:**
- Create: `deploy/backup.sh`, `deploy/restore-drill.sh`, `deploy/backup.Dockerfile` (alpine + `postgresql17-client`, `age`, `rclone`), `docs/ops/RESTORE-DRILL.md`
- Modify: `deploy/compose.prod.yaml` (`backup` service with a nightly loop, 03:15 local, no extra scheduler dependency), `deploy/.env.production.example`

**Interfaces:**
- Produces: `backup.sh`: `pg_dump -Fc --exclude-table-data=cache --exclude-table-data=cache_locks --exclude-table-data=sessions --exclude-table-data=jobs`, piped through `age -r $BACKUP_AGE_RECIPIENT` and `rclone rcat $BACKUP_REMOTE:context9/context9-$(date -u +%F).dump.age`; keeps the newest `BACKUP_KEEP` (default 4) objects; exits non-zero and POSTs to `ALERT_WEBHOOK_URL` on any failure; writes `last_backup_ok` (epoch) read by Task 19's snapshot (add the gauge `context9_last_backup_age_seconds` and its alert, over 36 h). The age private key is **not** on the box (only the recipient); it is held by the owner (documented). `restore-drill.sh <object>`: fetch, decrypt with the key file given, restore into a throwaway Postgres container, run `laravel migrate --pretend` (no pending), count `libraries`, `library_versions`, `snippets`, then boot the release image against it and answer one `query-docs` for the biggest library; prints elapsed time and the counts.
- Consumes: Task 20.

- [ ] **Step 1: Write the failing check:** `deploy/restore-drill.sh --selftest` (creates a small database with fixture rows, backs it up to a local MinIO container's bucket via `rclone`, restores, compares counts) — Expected before implementing: script missing.
- [ ] **Step 2: Implement** both scripts; rehearsal uses MinIO (`quay.io/minio/minio`) as the S3 target, scratch data under `/tmp/context9-m5-backup/`.
- [ ] **Step 3: Run** `deploy/restore-drill.sh --selftest` — Expected: prints counts equal before and after, exit 0.
- [ ] **Step 4: Backup size.** Dump the rehearsal database after Task 24's sample has been indexed (or after Task 23 seeds it); record compressed bytes per snippet in `docs/ops/RESTORE-DRILL.md`. If the projected 1M-snippet dump exceeds the free object-storage tier (10 GB at Backblaze B2 and Cloudflare R2, 20 GB at Oracle), write the consequence (shorter retention, or exclude `embedding` and re-embed on restore, with its cost from Task 24) as a decision in that file.
- [ ] **Step 5: Commit** `feat(deploy): nightly encrypted dumps to an S3-compatible bucket, and a restore drill`.

**Done when:** the self-test passes and `docs/ops/RESTORE-DRILL.md` has a drill record (date, object, elapsed, counts) from the rehearsal in Task 23.

---

### Task 22: Release image for arm64, and the install script

**Files:**
- Create: `deploy/install.sh`, `deploy/update.sh`, `deploy/build-image.sh`
- Modify: `Dockerfile` (multi-arch notes, `HEALTHCHECK`), `docs/ops/RUNBOOK.md`

**Interfaces:**
- Produces: `deploy/build-image.sh [tag]` runs `docker buildx build --platform linux/arm64 -t context9:<tag> --load .` (on this Mac, native; on x86 CI, QEMU, which the script notes is slow); `deploy/install.sh` (run **by the owner on the VM**, never by the implementer): checks Docker ≥ 26 and `arm64`, creates the data dirs, runs `gen-secrets.sh` if no env file, pulls or loads the image, `docker compose up -d --wait`, runs `laravel config:check` inside the image, prints the three owner-only values still to fill. `deploy/update.sh <tag>`: `migrate` job first, then rolling restart of `server`, `worker*`, `scheduler`; keeps the previous tag for rollback (`update.sh --rollback`; migrations are forward-only, so rollback is code-only and the script says so).
- Consumes: Tasks 20, 21.

- [ ] **Step 1: Write the failing check:** `deploy/install.sh --dry-run` prints each action without running it; before the script exists, `bash -n deploy/install.sh` fails.
- [ ] **Step 2: Implement** the scripts; `bash -n` and `shellcheck` (if installed) pass.
- [ ] **Step 3: Run** `bash -n deploy/*.sh && deploy/install.sh --dry-run` — Expected: lists the steps, exits 0 without touching Docker.
- [ ] **Step 4: Commit** `feat(deploy): arm64 image build, install and update scripts`.

**Done when:** the dry run output is pasted into `docs/ops/RUNBOOK.md` as the "what install does" section.

---

### Task 23: The rehearsal, including hostile traffic

Clears the od "no-go for anything reachable from outside" verdict (or says exactly what still blocks).

**Files:**
- Create: `deploy/rehearse.sh`, `deploy/hostile.sh`, `docs/m5/REHEARSAL.md`
- Modify: `docs/m5/LOADTEST.md` (fill the tables), `docs/ops/RUNBOOK.md` (written *from* this run), `docs/ops/RESTORE-DRILL.md` (drill record)

**Interfaces:**
- Produces: `deploy/rehearse.sh up|down|status` brings `deploy/compose.prod.yaml` up on this Mac under project `context9-rehearsal`, data in `/tmp/context9-m5-rehearsal/`, host ports 8080/8443 (never 80, 443, 8091, 5432, 11434, so the demo stack is untouched), `C9_HOST=context9.localtest.me`, Caddy `tls internal`, services limited to `cpus: 4` / `mem_limit: 8g` in total, fake GitHub OAuth app values (login tested with `social::fake` in the feature tests, and by hand only if the owner has created a dev OAuth app). `deploy/hostile.sh` runs the scenarios below against it and prints PASS/FAIL per line.
- Consumes: everything above.

- [ ] **Step 1: Write `deploy/hostile.sh`** (each scenario is one function with an expected outcome): (1) `curl -H 'X-Forwarded-For: 9.9.9.9' https://…:8443/…` 100 times: the quota counts the real client network, not 9.9.9.9, and `X-RateLimit-Remaining` counts down for the caller; (2) a direct request to `server:8000` from outside the compose network is impossible (`docker run --network host curlimages/curl 127.0.0.1:8000` fails; the host has nothing on 8000); (3) `nmap`-free port check: `docker compose ps --format json` shows only caddy with published ports; (4) `/metrics` from outside is 404 even with the right token; (5) 80 distinct lookup names of a fake registry from one network: the 11th is `Throttled`; from 31 keys: the global hourly stops at 60; (6) a fixture git repo served by a local git daemon container (`git daemon`) with 9 `previousVersions` and 100k sections: run ends `failed: over the limit` within the cap, the operator queue keeps moving (a `library:refresh` job started during it completes); (7) a 10 MB body to `/mcp`, `/api/v2/feedback`, `/submit`: 413 at Caddy; (8) 500 identical `context` queries: 1 embedding, the rest hits (read from `/metrics`); (9) pause the `query-embeddings` container: `context` answers lexical with the header, `/ready` says degraded, `/` still renders; (10) a revoked key: 401; a malformed `ctx9sk-` key: 401; (11) 600 keyed requests/minute pass, 601st is 429; (12) CSRF-less POST to `/account/keys`: 419; (13) `kill -9` the server and worker containers: they return and `/ready` is 200 within 60 s; (14) a takedown during traffic: the cached answer is gone on the next request.
- [ ] **Step 2: Run the rehearsal.** `deploy/rehearse.sh up`, seed with the eval corpus via `scripts/eval-stack.sh index` pointed at the rehearsal database (or `library:add` of three small repos), then `deploy/hostile.sh`, `scripts/loadtest.sh`, `deploy/restore-drill.sh` against last night's dump (run `backup.sh` once by hand first). Expected: every hostile line PASS; load tables filled; drill record written.
- [ ] **Step 3: Write `docs/m5/REHEARSAL.md`** with the commands you ran, the PASS lines, the failures you hit and how each was fixed (fix them in code with a test in the owning task's file, in this commit or a follow-up commit named for the task). A FAIL you cannot fix becomes a named blocker at the top of the file and in the report to the owner.
- [ ] **Step 4: Run** `cargo test --workspace && npm run check` — Expected: PASS.
- [ ] **Step 5: Commit** `docs(ops): the rehearsal, the hostile-traffic results, the runbook`.

**Done when:** `docs/m5/REHEARSAL.md` shows 14/14 PASS (or lists the blockers), the runbook sections (start, stop, update, rollback, backup, restore, rotate a secret, handle a takedown, read the status page, what each alert means and what to do) are written from commands that worked, and `docker ps` shows the demo stack untouched.

---

### Task 24: Capacity and cost report

**Files:**
- Create: `scripts/capacity.sh`, `docs/COSTS.md`
- Modify: `docs/PLAN.md` §5 (replace estimates with the measured numbers and link `docs/COSTS.md`)

**Interfaces:**
- Produces: `scripts/capacity.sh index|storage|latency|ram` run against the rehearsal stack (4 CPUs, 8 GB): `index` indexes the eval corpus (12 libraries) plus as many further real libraries as fit in a 12-hour budget (record how many), sampling `snippets indexed / wall seconds` every minute and the embed batch size in effect (`EMBEDDINGS_BATCH_SIZE`; also run with 1, 8 and 32 to pick the best on this CPU); `storage` reports `pg_total_relation_size` split into heap, TOAST and indexes per table, bytes per snippet and per library (median, p90), and the backup size; `latency` loads synthetic snippet rows (random embeddings with realistic text lengths, via `COPY`) to 100k, 500k and 1M in one version and one hundred libraries, then measures `context` p50/p95/p99 at 1, 4 and 16 concurrent callers cold and warm, with the exact scan and — if p95 at 1M exceeds 2 s — with the HNSW index, applying M4's gate (decision 11: kept only if p95 is at least 2× lower, top-50 recall ≥ 0.95 against the exact scan and the eval does not drop); `ram` samples `docker stats` for every service during `latency` at 16 callers and during `index`.
- Consumes: Tasks 15, 16, 23.

- [ ] **Step 1: Write `scripts/capacity.sh`** with the four modes and a `--dry-run` that prints the plan.
- [ ] **Step 2: Run it** on the rehearsal stack; raw output under `/tmp/context9-m5-capacity/`, summary tables in the report.
- [ ] **Step 3: Write `docs/COSTS.md`**: the measured table (snippets/s at the best batch size, bytes/snippet, p50/p95/p99 at each size and concurrency, RAM per service), then the **answer**: how many libraries the $0 box holds, as `min(disk, RAM-bound latency, indexing-time)` with the arithmetic, using the measured median snippets per library; the recommended box size; what changes if the embedding rate is far below §5's assumption (decision 12), as an option list with costs (a seed corpus indexed on a faster machine and restored, a smaller launch corpus, `halfvec` storage, a paid CPU box); the growth trigger numbers (alert at 70 % disk, library cap setting `LIBRARY_CAP`, see the next step).
- [ ] **Step 4: Add the cap.** `LIBRARY_CAP` (default 0 = none) refuses new on-demand and approved libraries when `count(libraries) >= cap`, with a test in `tests/ondemand_caps.rs` (`the_library_cap_stops_new_libraries`) and a metric `context9_libraries`; the report names the value to set.
- [ ] **Step 5: Run** `cargo test --test ondemand_caps && cargo test --workspace` — Expected: PASS. Update PLAN §5's table with the measured figures.
- [ ] **Step 6: Commit** `docs(costs): measured capacity on the target-like box, and the library cap it implies`.

**Done when:** `docs/COSTS.md` states a library count with its arithmetic, the recorded embedding rate, and the verdict on HNSW at 1M by the M4 gate; the eval row deferred in Task 5 (if any) is run here and recorded.

---

### Task 25: Owner-go checklist and close-out

**Files:**
- Create: `docs/ops/GO-LIVE.md`, `docs/m5/REVIEW-LEDGER.md` (final), `docs/m5/SUMMARY.md`
- Modify: `docs/PLAN.md` (status line: M5 done pending deploy; M5 task statuses; §7 decision 9 unchanged), `docs/CONTRACT.md`, `docs/QUICKSTART.md`, `.env.example`, `README.md`

**Interfaces:**
- Produces: `docs/ops/GO-LIVE.md`, the separate final step **performed only by the owner**, each line with who does it and the command or console to use: (1) create the free-tier ARM VM and open 80/443 (Oracle Cloud Always Free, Ampere A1; note the idle-reclaim policy and keep CPU use above the threshold with the real workload, and the region lock-in); (2) buy or point a domain; DNS A/AAAA to the VM; (3) create the GitHub OAuth app (callback `https://<host>/auth/github/callback`) and a no-scope personal access token for `GITHUB_TOKEN`; (4) create the object-storage bucket and keys (Backblaze B2 or Cloudflare R2 free tier) and an `age` keypair, keeping the private key off the box; (5) copy `deploy/` and the image to the VM, run `deploy/install.sh`, fill the three values; (6) first-boot checks (`config:check`, `/ready`, `/up`, TLS grade, `docs/m5/REHEARSAL.md`'s hostile list run against the real host with `deploy/hostile.sh --remote`); (7) first backup and a restore drill on a second box or local machine; (8) set `OPERATOR_GITHUB_IDS`; (9) decide whether to make the repository public (M6, not this step). "Not done by the implementer" is printed at the top.
- Consumes: all.

- [ ] **Step 1: Tick the ledger.** `docs/m5/REVIEW-LEDGER.md` lists every row of the table in this plan with the commit that fixed it or the accepted-risk entry; a test `tests/ledger.rs` (`every_open_item_is_closed_or_accepted`) reads the file and fails on an empty "Fixed in" cell.
- [ ] **Step 2: Docs.** CONTRACT (authentication, limits, caching headers, `X-Context9-Degraded`, 401 on a bad key, submissions endpoint), QUICKSTART (running behind a proxy, GitHub token, operator ids, submissions and moderation, backups), PLAN (statuses; T31–T37 marked done with the numbers from `COSTS.md`), `.env.example` (every new setting with its default and a comment).
- [ ] **Step 3: Final verification.** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && npm run types:check && npm run check && npm run build && deploy/check-compose.sh` — Expected: all green, test count at or above the baseline plus the new tests.
- [ ] **Step 4: Clean up.** Delete the scratch under `/tmp/context9-m5-*` that you created (target, rehearsal data, capacity runs) after copying the report artefacts that are cited into `docs/`; stop and remove the rehearsal and test containers; list what you deleted and what you kept.
- [ ] **Step 5: Commit** `docs: milestone 5 done and deploy-ready, with the owner's go-live checklist`. Do not push, tag or open a PR.

**Done when:** the verification command passes, `docs/m5/SUMMARY.md` lists each T31–T37 done-when and the evidence, and `GO-LIVE.md` is the only place a cloud account, a domain or a secret from outside is mentioned as a to-do.

---

## Self-review

- **Spec coverage.** T31 → Tasks 6–8; T32 → 1, 11–14; T33 → 4, 9, 10; T34 → 8, 15, 16; T35 → 17–19, 21; T36 → 20, 22, 23; T37 → 24; the website-quality note stays out of scope on purpose (it needs document dates the index lacks, and it measures on a website question set that does not exist; PLAN keeps it a later milestone). Creator's calls 1–8 map to: 1 → 20–23, 25; 2 → 2, 4, 8, 15, 16; 3 → 6, 7; 4 → 1, 11–14; 5 → 9, 10; 6 → 17–19; 7 → 24; 8 → 3. Every open item of both reviews is in the ledger with a task or an accepted risk.
- **Names.** `client_network()` (Task 2) is the one used in 8, 17; `KeyId` (7) in 8, 17; `ops::snapshot()` (19) in 14 (stubbed until 19); `throttle_api` (8); `shed::mode()` (16) in 17–19; settings names are the same in `Limits`, `.env.example` and the tests.
- **Proportion.** The plan holds interfaces and test names, not bodies; bodies appear nowhere.
