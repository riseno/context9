# Milestone 5: summary

**Done, deploy-ready on Laravel Cloud, not deployed.** No account, remote, domain, OAuth app, key or deploy was created. The owner's steps are in [GO-LIVE.md](../ops/GO-LIVE.md), and that is the only file that lists them.

Verification at the close (`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `npm run types:check`, `npm run check`, `npm run build`, `deploy/check-compose.sh`): all pass. **853 tests pass, 0 fail, 3 ignored** (the milestone began at 574). The eval on the self-host profile equals `eval/baseline.json` on every metric (hit@5 0.850, MRR 0.730, code@10 0.800; holdout 0.857 / 0.706 / 0.769).

## The retarget

On 2026-12-24 the owner moved the hosted target from a free-tier VM to Laravel Cloud. Rulings C1 to C8 and their commits are in [REVIEW-LEDGER.md](REVIEW-LEDGER.md#retarget-to-laravel-cloud). The self-host compose remains as a second path.

## T31 to T37: each done-when, and the evidence

| Task | Done when | Evidence |
| --- | --- | --- |
| **T31** accounts and free keys | anonymous and keyed limits differ in tests; keys revocable | Tasks 6 to 8: `tests/auth_github.rs` (login keeps only the id and login, no token stored, the driver asks for no scope), `tests/api_keys.rs` (hashed at rest, shown once, three active, a bad key answers 401 with a bearer challenge, revocable), `tests/limits.rs` (60 a minute anonymous, 600 keyed, global hourly and daily ceilings); rehearsal checks 1, 10, 11 |
| **T32** web UI | pages work end to end with the `inertia-frontend` conventions; type-check and lint pass | Tasks 1, 11 to 14: home, about, takedown, library search and pages, login, account with keys, submit, report, the operator queue and status; `tests/web_pages.rs`, `tests/web_shell.rs`; `npm run types:check` and `npm run check` pass. **Never opened in a browser: `/submit`, `/report`, `/admin/queue`, `/admin/status`** (GO-LIVE step 8) |
| **T33** submission and moderation | tests for each rejection reason and takedown; a written threat model | Tasks 4, 9, 10: `tests/submissions.rs`, `tests/moderation.rs`, `tests/safety_screen.rs`, `tests/ondemand_*.rs`; [SECURITY-MODEL.md](../SECURITY-MODEL.md), [TAKEDOWN.md](../TAKEDOWN.md); rehearsal checks 5, 6 and 14 (a takedown is effective at once, not served from the cache) |
| **T34** caching and rate limits | a load test shows the hit-rate effect and the shedding order; limits documented | Tasks 15, 16, 23: `tests/cache_response.rs`, `tests/shed.rs`; [LOADTEST.md](LOADTEST.md) (warm 549 requests a second at p50 7 ms, 55 % hits in the first pass; a stalled embedder 100 % lexical, never waiting past 5 s; flood from one address 119 successes); CONTRACT's Limits and Caching sections |
| **T35** observability and backups | restore drill performed and recorded | Tasks 17 to 19, 21: access lines, `/metrics`, `/ready`, alerts, `backup:run`; [RESTORE-DRILL.md](../ops/RESTORE-DRILL.md) records three drills (the self-test, the eval corpus, and an object `backup:run` wrote in the Cloud-like rehearsal: 12,698 snippets restored and answered in 7 s); [RUNBOOK.md](../ops/RUNBOOK.md) |
| **T36** deployment | "staging serves `/mcp` and `/api/v2` from a CI-built image" becomes: the Cloud profile is complete and a Cloud-like rehearsal serves them | Tasks 20, 22, 23: [LARAVEL-CLOUD.md](../ops/LARAVEL-CLOUD.md), `deploy/cloud.env.example`, [BUILD.md](../ops/BUILD.md) (cold build 2.2 minutes at 4 CPUs, 3.9 at 2, against Cloud's 15), [REHEARSAL.md](REHEARSAL.md): **14 of 14 hostile-traffic checks pass**, the stack survives a killed process and a stalled embedder |
| **T37** capacity and cost | `docs/COSTS.md` with measured numbers and a recommended box size | Task 24: [COSTS.md](../COSTS.md): 1.41 snippets a second on CPU (23.5 hosted, $1.30 per million snippets), 11.2 KB a snippet at 1024 dimensions, one 100,000-snippet version costs 0.6 s of 1 CU, **about 360 libraries on 1 CU**, so `LIBRARY_CAP=300`; **Starter at about $45 a month** against Growth at $84; the HNSW gate passes at 250,000 rows and on the real corpus, and is deferred past 100,000 snippets in a version |

## The review ledger

Every row of the two reviews' tables has its fixing commit or an accepted risk: [REVIEW-LEDGER.md](REVIEW-LEDGER.md), checked by `tests/ledger.rs` (`every_open_item_is_closed_or_accepted`).

## Deviations from the plan, and from the briefs

- **The capacity sample is 12 libraries and synthetic rows, not 500 real libraries or a 2-hour index run.** At 1.41 snippets a second two hours embed one django, so the run would have repeated a number already measured; throughput was measured at three batch sizes instead.
- **MinIO is replaced by Versity's S3 gateway** in the drill and the rehearsal: quay.io's image would not pull (401).
- **`sh -c`, not `sh -s`,** runs `deploy/backup.sh` from `backup:run`, so a tool that reads standard input cannot eat the script.
- **The rehearsal's GitHub token is a placeholder, fixtures come from a volume,** and the sizes are scaled to a 7 GB Docker VM; the rehearsal cannot show Cloudflare, Cloud's real proxy hop or Cloud's log socket.
- **The HNSW gate was measured at 250,000 rows, not 1,000,000,** because the index cannot be built in 7 GB (the build was OOM-killed after 13 minutes). The vector half is 300× faster there; the eval half ran on the real qwen3 corpus with the index.
- **The embedding profile's prefixes are explicit.** E2's "no prefix" run had used nomic's, because laravel-rust reads an empty variable as unset; both settings were re-measured, the prefixes ship as the hosted default, and `config:check` refuses a prefix that does not end in a space ([eval/RESULTS.md](../eval/RESULTS.md)).
- **A no-match query during an embedding outage is a 500, by design** (a failed embedding with nothing found by full text must not be cached as "not found"); an agent asking something with no lexical match while the provider is down gets an error until it returns.
- **QUICKSTART's per-minute limit now says IPv6 /48**; the feedback section's mention of a /64 and its /48 is right (the daily limits hold for both) and stays.

## Unverified until a real deploy

Each is checked by a line of GO-LIVE step 8 and listed in [LARAVEL-CLOUD.md](../ops/LARAVEL-CLOUD.md#what-is-unverified-until-a-real-deploy):

- The `X-Forwarded-For` shape that reaches the app (does the Cloudflare hop append?).
- Whether Cloud's edge replaces a `Cloud-Request-ID` a caller sent.
- Cloud's builder CPU and memory, and the real build time.
- The per-CU connection limit of Serverless Postgres; the price of point-in-time history; the duration of a restore.
- The versions of `git`, `pg_dump` and `gpg` in Cloud's runtime image.
- Whether Cloud's disk figure includes the application.
- Whether the edge's WAF refuses legitimate questions that contain code.
- That the four operator pages work in a browser.
- Sentry at runtime (the release image has the feature off).
