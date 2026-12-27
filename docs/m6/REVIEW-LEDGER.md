# M6 review ledger

Every loose end that M6 started with: the two items M5 deferred and its one unmeasured claim ([SUMMARY.md](../m5/SUMMARY.md)), and what the first boot of production found. Each names the test and the commit that closed it, or the risk accepted. "Closed" means closed in this repository: production changes only when the owner runs [LAUNCH.md](../ops/LAUNCH.md). `tests/m6_ledger.rs` checks the table.

| Item | Found by | Test | Fixed in |
| --- | --- | --- | --- |
| CI failed at `cargo fmt`: `rust-toolchain.toml` overrides the action's components | first boot (CI) | `deploy_files::ci_installs_the_components_it_runs` | `c28a0fd` (CI itself has not run since: LAUNCH step 1) |
| Cloud built with Node 26, as `engines` allowed it | first boot | `deploy_files::node_pin_matches_what_cloud_honours` | `c28a0fd`; whether Cloud honours the pin is LAUNCH step 2 |
| `hostile.sh` check 1 failed on its own margin over a slow round trip | first boot | `deploy_files::hostile_check_1_allows_for_the_time_it_took` | `681f829`, `40ab031` |
| `/admin/*` routes were custom verbs | M5 deferred | `moderation::admin_routes_are_resources` | `6602648` |
| Self-host `TRUSTED_PROXIES` covered the whole `c9` subnet | M5 deferred | `deploy_files::self_host_trusts_only_the_edge` | `9f659fb` |
| HNSW recall for a version that is a small share of the table was not measured | M5 deferred | `retrieval::bench_small_share_hnsw` (ignored; run by hand, synthetic vectors) | `f901572`, `3065549`; no index is added, and Cloud's pgvector version is LAUNCH step 10 |
| django on production stopped at the on-demand file cap | first boot | `library_commands::adopt_makes_an_on_demand_library_the_operators` | `1a4c748`; the owner runs it, LAUNCH step 4 |
| The capture test of the operator audit failed now and then | M6 Task 17 | `moderation::every_operator_action_is_audited_without_its_text` | `ce90725` |
| HSTS is not on in production | first boot | none: a Cloud setting | accepted until the owner turns it on, LAUNCH step 11 (GO-LIVE step 6) |
| Two networks counting apart was not shown on production, so on-demand stays off | first boot | none: needs a second network | accepted until the owner checks, GO-LIVE step 8 |
| Duplicate and history token shares are worse than `eval/baseline.json`'s, while the tokens themselves fell | M6 Task 8 | `eval:run --strict` (exits 1 on these two) | accepted by the owner, 2026-12-26 ([RESULTS.md](../eval/RESULTS.md), "M6 close"); gate and baseline unchanged |
| No off-platform backup can be written on Starter at the seeded size | M6 Task 21 | none: measured in [COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit) | accepted by the owner, 2026-12-26: point-in-time restore is the only backup ([RUNBOOK.md](../ops/RUNBOOK.md), "Back up") |

## Follow-ups accepted from the final review

The final review (Task 28) found no code defect that blocks the deploy. What it asked for before the owner acts is fixed ([SUMMARY.md](SUMMARY.md), "Review fixes"). These are accepted as they are, for after the deploy.

| Follow-up | Why it can wait |
| --- | --- |
| A thin repository with a docs site can fail its run on `INGEST_MAX_FILES` instead of the site being cut | needs fewer than 8 doc files beside about 1,900 example files; `library:seed --report` lists it as failed. The fix is to cut the page budget to the files left |
| Versioned doc folders that collide or do not fit the version cap are indexed nowhere; Docusaurus' unreleased `docs/` is served as `latest` | each run records a warning, and LAUNCH step 5 says how to read it and how to turn folders off. The fix is to leave out only the folders that became versions |
| Docs sites' content licences are not checked (R7), and the eval has no question written against site content | the owner decides at LAUNCH step 7, `DOCS_SITE_MAX_PAGES=0` included |
| `library:adopt --sync` in a Commands tab that times out can leave the run holding its unique key | not reproduced; `workflow:recover` wakes such a run once the queues are idle |
| The seeder is an hours-long command in a tab that can time out | running it again goes on where the database says (RUNBOOK, "Seeding") |
| The Sponsor button shows from `.github/FUNDING.yml` when the repository goes public, before the Sponsors profile exists | GO-PUBLIC steps 5 to 8 follow each other; whether GitHub shows the button before enrolment was not checked |
| The public scan reads no binary file, allows its own three files whole, and misses URL-encoded paths and other local ports | today's binaries are a favicon and two fonts, checked by hand; no such form is in the tree |
| MCP `tokens` sent as a float fails the call; REST `tokens` beyond `i64` answers 400 | the upstream Context7 client sends no `tokens` |
| `release.yml`'s release job can write on a dry run too, and actions are pinned by major tag | no path publishes: the only `gh release` call makes a draft, on a tag push |
| Deferred task minors: on-demand caps of a live first run at adopt, no 422 test for `/admin/takedowns`, expected sections compared by count, p95 not gated, zero-width and percent-encoded titles, repeated descriptions, no `sync_folders` survival test, a site lost on a re-index while it is down, licence and ranking gaps in the seed list, no off-host 301 test, `seed:check` after a rate limit, changelogs outweighing docs, oversize clones tried 3 times, failed libraries holding cap places | none changes what the deploy does to live data beyond what is listed above; LAUNCH step 9 reviews the failed libraries |
| The release workflow and the container build have never run on GitHub | GO-PUBLIC step 6's dry run and LAUNCH step 1's check |
