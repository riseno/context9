# M6 review ledger

Every loose end that M6 started with: the two items M5 deferred and its one unmeasured claim ([SUMMARY.md](../m5/SUMMARY.md)), and what the first boot of production found. Each names the test and the commit that closed it, or the risk accepted. "Closed" means closed in this repository: production changes only when the owner runs [LAUNCH.md](../ops/LAUNCH.md). `tests/m6_ledger.rs` checks the table.

| Item | Found by | Test | Fixed in |
| --- | --- | --- | --- |
| CI failed at `cargo fmt`: `rust-toolchain.toml` overrides the action's components | first boot (CI) | `deploy_files::ci_installs_the_components_it_runs` | `42aa5cb` (CI itself has not run since: LAUNCH step 1) |
| Cloud built with Node 26, as `engines` allowed it | first boot | `deploy_files::node_is_pinned_to_22` | `42aa5cb`; whether Cloud honours the pin is LAUNCH step 2 |
| `hostile.sh` check 1 failed on its own margin over a slow round trip | first boot | `deploy_files::hostile_check_1_allows_for_the_time_it_took` | `c2ffdf2`, `cefb43e` |
| `/admin/*` routes were custom verbs | M5 deferred | `moderation::admin_routes_are_resources` | `34d76c8` |
| Self-host `TRUSTED_PROXIES` covered the whole `c9` subnet | M5 deferred | `deploy_files::self_host_trusts_only_the_edge` | `8c6fd64` |
| HNSW recall for a version that is a small share of the table was not measured | M5 deferred | `retrieval::bench_small_share_hnsw` (ignored; run by hand, synthetic vectors) | `1fd2a0d`, `3092faf`; no index is added, and Cloud's pgvector version is LAUNCH step 10 |
| django on production stopped at the on-demand file cap | first boot | `library_commands::adopt_makes_an_on_demand_library_the_operators` | `76719b2`; the owner runs it, LAUNCH step 4 |
| The capture test of the operator audit failed now and then | M6 Task 17 | `moderation::every_operator_action_is_audited_without_its_text` | `1f33361` |
| HSTS is not on in production | first boot | none: a Cloud setting | accepted until the owner turns it on, LAUNCH step 11 (GO-LIVE step 6) |
| Two networks counting apart was not shown on production, so on-demand stays off | first boot | none: needs a second network | accepted until the owner checks, GO-LIVE step 8 |
| Duplicate and history token shares are worse than `eval/baseline.json`'s, while the tokens themselves fell | M6 Task 8 | `eval:run --strict` (exits 1 on these two) | accepted by the owner, 2026-12-26 ([RESULTS.md](../eval/RESULTS.md), "M6 close"); gate and baseline unchanged |
| No off-platform backup can be written on Starter at the seeded size | M6 Task 21 | none: measured in [COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit) | accepted until the owner chooses, LAUNCH (before step 1) |
