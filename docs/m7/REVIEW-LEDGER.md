# M7 review ledger

The ten items of the milestone: the brief's nine, numbered as in the plan's self-review, and the independent review. Each names the tests and commits that close it, or the risk accepted. "Closed" means closed in this repository: production changes only when the deployer runs the launch list. `tests/m7_ledger.rs` checks the table.

| # | Item | Test | Fixed in |
| --- | --- | --- | --- |
| 1 | Changelogs leave all but a capped summary; upgrade guides stay whole | `ingest_selection::a_changelog_keeps_its_newest_sections_and_its_library_indexes`, `ingest_selection::upgrade_and_migration_guides_stay_whole_in_a_release_folder`, `library_prune::apply_keeps_the_newest_history_and_the_guides_and_runs_once` | `73269ac`, `470d9fd`, `863812e` |
| 2 | Translated pages, fixtures and generated files leave the index | `ingest_selection::a_translations_folder_is_left_out_beside_english_docs`, `ingest_selection::translations_stay_when_the_repository_has_no_english_docs`, `library_prune::translated_pages_are_removed_beside_their_english` | `23e3816`, `a59e782`, `bc7cb0c`, `4d08462`, `ac1d3ea`, `df7b539`, `8e2ab1b`, `6d37122` |
| 3 | A large library never answers `/api/v2/context` with a 500 | `statement_timeout::a_cancelled_ranking_answers_from_full_text`, `statement_timeout::a_ranking_cancelled_twice_is_busy_never_a_server_error` | `053a015`; the cause is reproduced, not confirmed from production's logs ([FASTAPI-500.md](FASTAPI-500.md)) |
| 4 | The repositories that failed now index, and a failed run holds no place | `ingest_selection::past_the_files_cap_the_docs_folder_is_kept`, `seed_command::a_failed_first_run_holds_no_place` | `5ce5f0b`, `2924f2c` |
| 5 | Thin libraries: AsciiDoc and RDoc are read; a docs site is switched on per library | `ingest_selection::asciidoc_and_rdoc_files_are_read`, `ingest_website::only_the_switched_on_library_crawls_its_site` | `95a9933`, `487c70c`, `96251cd`, `ce56025`; `include::` is not followed |
| 6 | Latency: each phase timed, and where the time goes measured | `api_v2::server_timing_names_the_phases_that_ran` | accepted: the 1 s uncached p95 is not shown to be reached and no latency fix was made (`b1cc600`, `108cd1d`, `dc633c0`; [LATENCY.md](LATENCY.md)); the deployer measures production |
| 7 | Seeding in batches that stop on time and size, and costs from production's mean | `seed_command::a_database_at_the_size_limit_takes_nothing`, `seed_command::at_the_time_limit_it_adds_no_more_and_a_rerun_goes_on`, `seed_list::costs_md_shows_the_seed_arithmetic` | `edb5d56`, and the commit that adds this file ([COSTS.md](../COSTS.md#the-seeded-launch-corpus)) |
| 8 | Node on Cloud | `deploy_files::node_pin_matches_what_cloud_honours` | `1b63e3d` (Cloud ignores the pin; the Runtime setting is not yet looked at) |
| 9 | Stay on Starter; production is not touched by the implementer | none: a rule of the work | accepted: nothing was pushed, deployed, pruned or seeded; the steps are the deployer's (Task 17) |
| 10 | An independent review on Opus | none: a review, not a behaviour | accepted: it ran on `b76faab` (0 Critical, 4 Important, 10 Minor), each in the table below; Important 4 waits for the owner |

## Review findings

The independent review's findings, I for Important and M for Minor. An "open risk" is not fixed, and the owner has not accepted it.

| Finding | Status | Test or risk |
| --- | --- | --- |
| I1: each deleted document scans all of `snippets` | fixed (`b933a70`, timed in `76a8a7c`) | `library_prune::the_snippets_document_foreign_key_is_indexed`; not timed on Cloud |
| I2: no undo, a dry run of counts only, wrong recovery advice | fixed in part (`8e2ab1b`, `6d37122`) | `library_prune::a_dry_run_names_the_folders_that_would_lose_snippets`, `library_prune::only_a_listed_translation_folder_keeps_translations`. Open risk: only point-in-time restore undoes `--apply`, the dry run names 10 folders a library, not every path, and release history has no per-repository escape |
| I3: path rules drop plausible English pages | fixed in part (`df7b539`, `6d37122`) | `select::translations`, `select::fixtures`, `ingest_selection::translations_under_a_listed_translation_folder_are_kept`. Open risk: `apidocs/`, `api-docs/`, `packages/test/`, `packages/build/`, `docs/history/` and a two-letter folder of a listed language (`packages/es/`) are still left out; no seed repository was checked for them, so read the dry run |
| I4: the eval gate is not met and was accepted by the implementer | **open: owner decision needed** | token waste .9118 to .9121, answer tokens 4299 to 4336; duplicate share .177 to .183 is within the accepted .193 ([RESULTS.md](../eval/RESULTS.md), "M7 close") |
| M1: `vX.Y.0` notes never stay whole | fixed (`df7b539`) | `select::a_patch_zero_names_a_feature_release`. Open risk: notes of an unreleased version can take one of the three places |
| M2: queued runs pass the size stop | not fixed; open risk, documented | the check is before each add; LAUNCH-M7 step 9 and the RUNBOOK give the worst case and how to lower it |
| M3: the docs-site advice deletes feedback and statistics | fixed (`568c9fe`, LAUNCH-M7 step 10) | `library_commands::the_docs_site_switch_needs_an_operator_library_a_docs_url_and_a_licence_note`. Open risk: `library:docs-site` cannot set a `docs_url`, so removing is still the only way |
| M4: COSTS.md's price and memory claim assume different CUs | fixed in the text | `seed_list::costs_md_shows_the_seed_arithmetic`. Open risk: how long Cloud keeps the database scaled up, and so the real bill ($49 to $105), is not measured |
| M5: no way to retry failed runs without seeding | not fixed; open risk, documented | LAUNCH-M7 step 7 warns and gives the order; no `--retry-only` was added |
| M6: SEED-RESUME.md contradicts LAUNCH-M7 | fixed in the text | it points to LAUNCH-M7 step 9 |
| M7: items marked "fix before the end" still open | fixed (`17e13e7`, `568c9fe`, `b1027bd`, and the commit of this table for `limits.rs` and `.env.example`) | `ondemand_caps::a_library_serving_another_version_holds_a_place`, `seed_command::a_stop_counts_the_failed_runs_still_to_retry`; the rest is under "Open follow-ups" |
| M8: the vector length filter admits one dimension off | not fixed; open risk | after a model change that moves the length by exactly one dimension, a half re-embedded version would answer 500; real model changes move it by hundreds |
| M9: every doc file is checked out before selection | not fixed; open risk | disk and inodes are bounded only by the clone size; a hostile repository can use them on each refresh |
| M10: `Server-Timing` shows that an answer was cached | not fixed; open risk | it tells anyone that the same question was asked in the last `CACHE_RESPONSE_SECONDS`, which response time already shows |

## Deviations accepted

| Deviation | Why |
| --- | --- |
| `cargo deny check` was not run at the close-out | cargo-deny is not installed here and nothing was installed for it; M7 adds no crate, and CI's `audit` job runs it on the pull request |
| `funding/ledger.json`, `GO-LIVE.md` and `LARAVEL-CLOUD.md` still quote the M6 estimate (1,543 snippets a library, does not fit) | they are the owner's published figures; [COSTS.md](../COSTS.md#the-seeded-launch-corpus) has the new ones |

## Needs the owner's decision

**The eval gate is not met.** `eval:run --strict` against `m7-before.json` exits 1: token waste .9118 to .9121 and answer tokens 4299 to 4336 rose, which the plan does not allow. The duplicate share, .177 to .183, is within M6 close's accepted .193. Translated pages and old release notes left the index and other sections took their places; no hit, recall, MRR or code metric drops ([RESULTS.md](../eval/RESULTS.md), "M7 close"). Nobody has accepted the two rises.

## Open follow-ups

Found by the task reviews and not fixed.

| Follow-up | From |
| --- | --- |
| `library:docs-site --disable` says "off" while `DOCS_SITE_MAX_PAGES` above 0 still crawls a thin library | Task 10 |
| Weak tests for `--max-minutes 0` | Task 14 |
| A question with no library in a file with none loads with an empty ID | Task 1 |
| One English page in a repository in another language drops that language's pages; English pages only under versioned folders count as English for the default version | Task 3 |
| `library:add --sync` errors after about 600 s of embedding; a first file over the total cap reads "no documentation files"; byte-cap tests are thin | Task 5 |
| `include::` is not followed; `README.adoc` and `.rdoc` give no description | Task 6 |
| `library:prune-*` take the default version's filter and do not recompute `trust_score`; busy and re-indexed counts are untested | Task 7 |
| The vector length filter admits a vector one dimension off; a timeout header replaces the shed or failed one; the full-text retry can still answer 500 | Task 8 |
| Operator refresh paths restart failed runs without a cap check; a failed lookup spends quota and then answers busy | Task 9 |
| A dropped request is not observed in the phase timings | Task 11 |
