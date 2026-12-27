# M7 review ledger

The ten items of the milestone: the brief's nine, numbered as in the plan's self-review, and the independent review. Each names the tests and commits that close it, or the risk accepted. "Closed" means closed in this repository: production changes only when the deployer runs the launch list. `tests/m7_ledger.rs` checks the table.

| # | Item | Test | Fixed in |
| --- | --- | --- | --- |
| 1 | Changelogs leave all but a capped summary; upgrade guides stay whole | `ingest_selection::a_changelog_keeps_its_newest_sections_and_its_library_indexes`, `ingest_selection::upgrade_and_migration_guides_stay_whole_in_a_release_folder`, `library_prune::apply_keeps_the_newest_history_and_the_guides_and_runs_once` | `73269ac`, `470d9fd`, `863812e` |
| 2 | Translated pages, fixtures and generated files leave the index | `ingest_selection::a_translations_folder_is_left_out_beside_english_docs`, `ingest_selection::translations_stay_when_the_repository_has_no_english_docs`, `library_prune::translated_pages_are_removed_beside_their_english` | `23e3816`, `a59e782`, `bc7cb0c`, `4d08462`, `ac1d3ea` |
| 3 | A large library never answers `/api/v2/context` with a 500 | `statement_timeout::a_cancelled_ranking_answers_from_full_text`, `statement_timeout::a_ranking_cancelled_twice_is_busy_never_a_server_error` | `053a015`; the cause is reproduced, not confirmed from production's logs ([FASTAPI-500.md](FASTAPI-500.md)) |
| 4 | The repositories that failed now index, and a failed run holds no place | `ingest_selection::past_the_files_cap_the_docs_folder_is_kept`, `seed_command::a_failed_first_run_holds_no_place` | `5ce5f0b`, `2924f2c` |
| 5 | Thin libraries: AsciiDoc and RDoc are read; a docs site is switched on per library | `ingest_selection::asciidoc_and_rdoc_files_are_read`, `ingest_website::only_the_switched_on_library_crawls_its_site` | `95a9933`, `487c70c`, `96251cd`, `ce56025`; `include::` is not followed |
| 6 | Latency: each phase timed, and where the time goes measured | `api_v2::server_timing_names_the_phases_that_ran` | accepted: the 1 s uncached p95 is not shown to be reached and no latency fix was made (`b1cc600`, `108cd1d`, `dc633c0`; [LATENCY.md](LATENCY.md)); the deployer measures production |
| 7 | Seeding in batches that stop on time and size, and costs from production's mean | `seed_command::a_database_at_the_size_limit_takes_nothing`, `seed_command::at_the_time_limit_it_adds_no_more_and_a_rerun_goes_on`, `seed_list::costs_md_shows_the_seed_arithmetic` | `edb5d56`, and the commit that adds this file ([COSTS.md](../COSTS.md#the-seeded-launch-corpus)) |
| 8 | Node on Cloud | `deploy_files::node_pin_matches_what_cloud_honours` | `1b63e3d` (Cloud ignores the pin; the Runtime setting is not yet looked at) |
| 9 | Stay on Starter; production is not touched by the implementer | none: a rule of the work | accepted: nothing was pushed, deployed, pruned or seeded; the steps are the deployer's (Task 17) |
| 10 | An independent review on Opus | none: not run yet | accepted until it runs (Task 17); its findings are added here |

## Deviations accepted

| Deviation | Why |
| --- | --- |
| `eval:run --strict` against `m7-before.json` exits 1: token waste .9118 to .9121, duplicate share .177 to .183, answer tokens 4299 to 4336 | translated pages and old release notes left the index and other sections took their places; no hit, recall, MRR or code metric drops, and the duplicate share is under M6 close's .193 ([RESULTS.md](../eval/RESULTS.md), "M7 close") |
| `cargo deny check` was not run at the close-out | cargo-deny is not installed here and nothing was installed for it; M7 adds no crate, and CI's `audit` job runs it on the pull request |
| `funding/ledger.json`, `GO-LIVE.md` and `LARAVEL-CLOUD.md` still quote the M6 estimate (1,543 snippets a library, does not fit) | they are the owner's published figures; [COSTS.md](../COSTS.md#the-seeded-launch-corpus) has the new ones |

## Open follow-ups

Found by the task reviews and not fixed yet. The first group was marked for a fix before the milestone ends.

| Follow-up | From |
| --- | --- |
| Fix before the end: `counted()` ignores a served non-default version; stale cap text in `RUNBOOK.md` and `src/config/limits.rs` | Task 9 |
| Fix before the end: `library:docs-site --enable` accepts a non-git library; `.env.example` lacks `DOCS_SITE_LIBRARY_PAGES`; the `--disable` message when the global budget is above 0 | Task 10 |
| Fix before the end: a `--retry-failed` time stop prints `0 waiting` with retries left; weak tests for `--max-minutes 0` and the retry-path stop | Task 14 |
| A question with no library in a file with none loads with an empty ID | Task 1 |
| One English page in a repository in another language drops that language's pages; English pages only under versioned folders count as English for the default version | Task 3 |
| `library:add --sync` errors after about 600 s of embedding; a first file over the total cap reads "no documentation files"; byte-cap tests are thin | Task 5 |
| `include::` is not followed; `README.adoc` and `.rdoc` give no description | Task 6 |
| `library:prune-*` take the default version's filter and do not recompute `trust_score`; busy and re-indexed counts are untested | Task 7 |
| The vector length filter admits a vector one dimension off; a timeout header replaces the shed or failed one; the full-text retry can still answer 500 | Task 8 |
| Operator refresh paths restart failed runs without a cap check; a failed lookup spends quota and then answers busy | Task 9 |
| A dropped request is not observed in the phase timings | Task 11 |
