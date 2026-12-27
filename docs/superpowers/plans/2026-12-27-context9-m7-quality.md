# context9 M7 (Quality and room on Starter) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make production's corpus smaller, cleaner and faster without leaving Laravel Cloud's Starter plan: stop indexing changelogs and translated pages, make large and unusual repositories index by smarter file selection, stop `/api/v2/context` from failing on large libraries, bring the uncached p95 under 1 s, and give the owner a documented, size-gated way to resume seeding.

**Architecture:** One pure path classifier (`src/ingest/select.rs`) decides, from a file's repository path, whether it is documentation, release history, a translation, a test fixture or generated output. The git fetch uses it to drop files and to *select* (not fail) when a repository holds more than `INGEST_MAX_FILES`; the pipeline uses it to cap release history to a short summary; two console commands apply the same rules to what is already stored. Retrieval gets per-phase timings, a bounded query shape and a warm-up; everything else is configuration, commands and owner steps. No new service, crate or paid resource.

**Tech Stack:** Rust 1.101 (`rust-toolchain.toml`), edition 2024, `laravel-rust` 0.5 (`database-postgres`, `ai`), Postgres 17 + pgvector, bash. No new crate, no new npm package.

**Spec:** this plan, which restates the owner's brief in [Decisions](#decisions-this-plan-makes); inputs: `docs/COSTS.md`, `docs/ops/LAUNCH.md`, `docs/m6/REVIEW-LEDGER.md`, `docs/eval/RESULTS.md`. Format reference: `docs/superpowers/plans/2026-12-25-context9-m6-launch.md`.

**Base:** `origin/main` at `a685431` (fetched 2026-12-27; the history was rewritten on 2026-12-26, so no older local branch is used). Branch `m7-quality`, nothing pushed. Commits are authored by the owner.

## Global Constraints

- **Stay on Laravel Cloud Starter**: one Flex 2 GiB app cluster, Serverless Postgres 0.25 to 1 CU, point-in-time restore as the only backup, `DOCS_SITE_MAX_PAGES=0`, `LIBRARY_CAP=300`. No plan upgrade, no new paid resource. Anything that raises the monthly bill above COSTS.md's $60 spending limit is an owner option with its price, never a default.
- **Production is not touched by the implementer.** Prune, re-index, seed and every setting change are owner steps in `docs/ops/LAUNCH-M7.md`, run by the deployer (Task 17). The only production reads in this plan are `GET`s that Tasks 1, 8 and 12 name for the deployer.
- **Eval rule.** Every change that can move an answer shows, in its commit message and as a row in `docs/eval/RESULTS.md`, the numbers before and after from `eval:run --strict --baseline eval/runs/m7-before.json` (Task 1). **No metric may drop**: hit@1/3/5/10, recall@5, MRR and code@10 must be at least the reference; token waste and answer tokens at most it. The duplicate and history token shares are held to the M6 close values the owner accepted (duplicate .193, history .044, `docs/eval/RESULTS.md`, "M6 close"), tolerance 0.002; `eval/baseline.json` is not edited. A task that would drop one is not done: change the design.
- Retrieval stays compatible: `resolve-library-id`, `query-docs`, `/api/v2/libs/search`, `/api/v2/context`, `/mcp` keep their shapes. No "Context7" branding in user-visible text.
- Laravel Rust APIs come from the docs bundled with the crate (`~/.cargo/registry/src/*/laravel-rust-0.5.0/docs/*.md`); read the one a task names first. Follow `AGENTS.md`. Comments only for a non-obvious why; `ponytail:` comments name the ceiling of a deliberate corner-cut.
- **Tests wipe the database they run against.** Own test database:
  `docker run -d --name context9-m7-test-pg -p 127.0.0.1:55510:5432 -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9_test --tmpfs /var/lib/postgresql/data pgvector/pgvector:pg17`
  `export DATABASE_URL=postgres://postgres:password@127.0.0.1:55510/context9_test CARGO_TARGET_DIR=$SCRATCH/context9-m7-target TMPDIR=$SCRATCH CARGO_PROFILE_DEV_DEBUG=0`
  A target directory of this worktree's own. All scratch (clones, eval data, dumps, logs) under `$SCRATCH/context9-m7-*`; if the scratch drive is not mounted, stop and report. Delete what you created at the end and report what was deleted and kept.
- Every task ends green on `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -j2 -- -D warnings` and `cargo test --workspace -j2` (plus `npm run types:check && npm run check` when it touches `resources/js`), then the ai-slop-cleaner pass on the files it touched (behaviour preserved; flag what would change behaviour), then one conventional commit. A task never lowers the passed-test count recorded in Task 1.
- Out of scope: any plan upgrade, `halfvec` or a dimension change, HNSW (still gated by COSTS.md's trigger), Windows, publishing crates, new ecosystems for the seed list, production changes.

## Decisions this plan makes

1. **Changelogs (brief item 1).** `is_history` is widened once, in `src/ingest/select.rs`, and `retrieval::rank::is_history` calls it, so ranking, the eval's history share, ingest and prune agree. It matches on a document's path: a directory or file stem that is one of the existing words, a stem that *starts* with `changelog`, `release-notes`, `release_notes`, `releasenotes`, `history` (so `CHANGELOG-v2.md`, `HISTORY-1.2.rst`), a `changelog.d/` or `changes.d/` directory, or `docs/releases/`-style directories already matched. History files are **not dropped**: each library keeps a capped summary of at most `INGEST_HISTORY_SNIPPETS` (default 40) snippets, the newest sections of its history files, so "what changed in 2.0", "breaking changes" and upgrade questions still find the latest releases. Upgrade and migration *guides* (`UPGRADING.md`, `docs/migration/…`) are documentation, not history, and stay fully indexed: they are what a version-upgrade answer should come from. `0` drops history entirely. *(Differs from the brief only in that the brief's "small capped summary" is the default rather than an option.)*
2. **Translations (item 2).** Path rule: a directory segment that is a language code (`ja`, `zh-cn`, `pt_BR`; two letters with an optional region, but `en`, `en-us`, `en_gb` are English) or a name in `translations`, `translation`, `i18n`, `l10n`, `locales`, `locale`, `lang`, `languages`, or `docs_src/translations`; a file stem or name suffix `.ja.md`, `_zh.md`. Content rule for what the path rule misses: a text whose letters are more than 50 % one non-Latin script (CJK, Hangul, Cyrillic, Devanagari, Arabic, Thai, Hebrew), counted over its first 4,000 characters, no new crate. German, French and Spanish are caught by path only, as a content test for them would need a language model. **English only unless the library has no English docs**: when every file of a library would be dropped as a translation, they are all kept and a warning says so.
3. **Selection beats a larger cap (item 4).** Over `INGEST_MAX_FILES` or `INGEST_MAX_TOTAL_BYTES`, the git fetch no longer fails: it ranks the files (`Class`, then depth, then path) and keeps the best that fit, with a warning naming what was left out. Fixtures, snapshots, generated API dumps and test trees are dropped before the count is made. A library with zero usable files still fails, with the reason.
4. **Thin libraries (item 5).** Measured while planning (GitHub tree listing of each repository, 2026-12-27): `spring-projects/spring-boot` holds 12,011 files of which 228 are `.adoc` and 191 of those sit under `documentation/`, and its docs are AsciiDoc; context9's parser reads Markdown, MDX, reStructuredText, HTML and notebooks only, so 6 snippets are what the README-class Markdown yields. `ruby/rake` has 8 doc files, all `.rdoc`. Neither is a size or crawling problem, so **crawling is not the answer**: Task 6 adds AsciiDoc and RDoc readers, and a run records how many doc-like files in unread formats it skipped so `library:seed --report` can say why a library is thin. The per-library docs-site switch is still designed (Task 11), off by default and requiring a recorded licence note.
5. **Failed libraries (item 4).** A library whose default version is in `error` and has never been served (`generation = 0`) does not count toward `LIBRARY_CAP`, and `library:seed --retry-failed` brings it back only if a place is free.
6. **Pruning frees rows, not bytes.** Deleting snippets makes room for new rows after autovacuum but does not shrink the database file; Neon bills and the seed gate reads the physical size. So prune reports the snippets and estimated bytes freed, and LAUNCH offers `VACUUM (FULL)` of `snippets` as a separate, owner-chosen maintenance step with its lock and disk cost (measured in Task 7). **The seed gate in Task 15 is on bytes, not on the count of 260**, because 260 libraries may not fit (see Disagreements in the report).
7. **Latency (item 6).** Measure first (Task 12, a phase breakdown on a 0.25 CU-shaped database), then do only what the numbers support. Candidates, in the order of cost: a query-embedding cache, a bounded full-text query, `pg_prewarm` of the most-queried versions on a schedule. **Raising Postgres' minimum CU is an owner option, not a default**: 0.5 CU costs about $19 a month more (COSTS.md's 730 h × $0.106 × 0.25), which alone takes the month from about $50 past the $60 limit with the seed list.
8. **Node (item 8).** Cloud's docs (checked 2026-12-27) give a Node version setting for Node runtimes only and no `.node-version`/`.nvmrc` support; this is a Rust application, so the pin is ignored. Task 16 tests a build command that runs the build under `node@22` from npm, or records that Cloud ignores the pin and the 26 build is green.

## Review Focus

The input classes the brief implies that no feature task would otherwise test; each line has its test in the task named.

1. English documentation under a path that looks like a translation or a test tree (`docs/locales/` in an i18n library, `testing/` or `tests/` that is the docs of a test framework): dropped only by a whole path segment, and never when it leaves the library with no English file (Tasks 2, 3).
2. A library that is nearly all changelog (aws-sdk-go-v2, 98 %): it keeps its newest release sections, the run does not end in "no snippets", and a version question still answers (Tasks 4, 14).
3. `library:prune-history` run twice, killed halfway, against a library that is re-indexing, or against a taken-down one: idempotent, resumable, never touches a staged generation (Task 7).
4. A repository whose docs sit nowhere recognisable (no `docs/`, thousands of Markdown files in packages and tests): selection keeps README and shallow files, warns, and never selects nothing (Task 5).
5. `/api/v2/context` for a 20,000-snippet library while the database cancels statements, the embedder is down, or full text matches half the version: `200` with an answer or a clean degraded one, never `500` (Task 8).

## Evidence gathered while planning

GitHub tree listings read on 2026-12-27 (counts of `.md .mdx .rst .txt .adoc .rdoc` blobs; the first-boot failures were "over the limit of 2000 documentation files"):

| Repository | Doc-like files | Where they sit | Cause |
| --- | --- | --- | --- |
| facebook/react | 2,074 | 1,871 under `compiler/packages/babel-plugin-react-compiler/src/__tests__`, 53 under its `docs/` | test fixtures (`.md` expected outputs) pushed past 2,000 |
| webpack/webpack | 8,258 (listing truncated at 41,522 paths, so more) | 7,768 under `test/fixtures`, 224 under `test/configCases` | test fixtures |
| aws/aws-sdk-js-v3 | 8,744 | `clients/client-ec2` 1,741 (869 under `test/snapshots/req`, 869 under `…/res`), sagemaker 916, rds 565, … | per-client test snapshots, and `CHANGELOG.md` in every package |
| ruby/rake | 8 | `doc/*.rdoc`, `README.rdoc` | not a size failure: `.rdoc` is not read, so no file qualifies |
| spring-projects/spring-boot | 286 | 228 `.adoc`, 191 of them under `documentation/` | AsciiDoc is not read |

Task 1 re-checks each by cloning with the app's own fetch and records the log; where a log disagrees with this table, the log wins and Task 5's fixture list is corrected.

## File Map

```
src/ingest/select.rs                  Class, classify, is_history, is_translation, select_files        (T2, T3, T4, T5)
src/ingest/{git,pipeline,mod}.rs, src/config/ingest.rs   apply the rules; INGEST_HISTORY_SNIPPETS       (T3, T4, T5)
crates/context9-parser/src/{adoc,rdoc,format,lib}.rs   AsciiDoc and RDoc readers                       (T6)
src/console/prune.rs, src/console/mod.rs                library:prune-history, library:prune-translations (T7)
src/retrieval/{search,rank}.rs, src/http/handlers/context.rs, src/mcp_tools.rs   never 500, query shape  (T8, T13)
src/models/library.rs, src/console/seed.rs              failed libraries off the cap, retry               (T9)
database/migrations/2027_01_02_100000_docs_site_switch.rs, src/console/library.rs, src/ingest/source/docs_site.rs   (T10)
src/observability/metrics.rs, src/retrieval/search.rs, scripts/latency-probe.sh   phases, Server-Timing   (T11, T12)
src/console/ops.rs (retrieval:warm), src/retrieval/{embed_cache}.rs                                      (T13)
src/console/seed.rs, src/config/seed.rs                 --max-minutes, --max-db-bytes                    (T14)
deploy/*, package.json, docs/ops/LARAVEL-CLOUD.md        Node                                             (T15)
eval/questions/*, scripts/eval-m7.sh, eval/runs/m7-*.json, docs/eval/RESULTS.md                          (T1, T16)
docs/COSTS.md, docs/ops/{LAUNCH-M7,RUNBOOK}.md, docs/m7/{SUMMARY,REVIEW-LEDGER}.md, tests/m7_ledger.rs   (T16, T17)
```

---

### Task 1: Baseline, diagnosis logs and the version-question eval set

**Files:**
- Create: `scripts/eval-m7.sh` (copy of `scripts/eval-m6.sh`, project `context9-m7-eval`, ports 55512/55513, data `$SCRATCH/context9-m7-eval`), `eval/questions/version-upgrade.json`, `docs/m7/BASELINE.md`, `eval/runs/m7-before.json`
- Modify: `eval/libraries.json` only if a question needs a library the corpus lacks (state why in `BASELINE.md`)
- Test: `tests/eval_questions.rs` (add `version_upgrade_questions_load`)

**Interfaces:** Produces `eval/runs/m7-before.json`, the reference every later task's `--strict` run compares against, and `eval/questions/version-upgrade.json`, at least 12 questions in the existing question schema (read `eval/questions/` and `src/eval/question.rs` first), each asking a release or upgrade question ("what changed in 2.0", "breaking changes upgrading from 1.x") of a corpus library that has a history file, expecting the history *or* upgrade-guide section.

- [ ] **Step 1: Write the failing test** `version_upgrade_questions_load`: the file parses, has at least 12 questions, every `library` is in `eval/libraries.json`, and at least 4 expect a path for which `rank::is_history` is true and at least 4 one for which it is false (an upgrade guide).
- [ ] **Step 2: Run** `cargo test --test eval_questions version_upgrade` → FAIL (no file).
- [ ] **Step 3: Write the 12 or more questions** by reading each library's real history and upgrade files in the eval corpus; note in `BASELINE.md` which library each came from.
- [ ] **Step 4: Run** the test → PASS. Then `scripts/eval-m7.sh --strict --baseline eval/baseline.json --out eval/runs/m7-before.json` on the unmodified branch.
- [ ] **Step 5: Record the baseline** in `BASELINE.md`: the passed-test count of `cargo test --workspace`; the run's summary (it must reproduce M6 close within 0.002: hit@1/3/5/10 .622/.787/.850/.945, recall@5 .831, MRR .730, code@10 .800, waste .910, duplicate .193, history .044, answer tokens 4226/4994); and the numbers of the new set.
- [ ] **Step 6: Reproduce the five failures** by running `library:add` for each repository of the Evidence table against the scratch database (no production), saving each run's `index_runs` error and warnings under `$SCRATCH/context9-m7-diagnosis/`; paste the cause per repository into `BASELINE.md`.
- [ ] **Step 7: Commit** `test(eval): version-upgrade questions and the M7 reference run`.

**Done when:** `m7-before.json` reproduces the M6 close within tolerance, and `BASELINE.md` has a measured cause for react, webpack, aws-sdk-js-v3, rake and spring-boot.

### Task 2: The path classifier (history, translations, fixtures, generated)

**Files:**
- Create: `src/ingest/select.rs` (`pub mod select;` in `src/ingest/mod.rs`)
- Modify: `src/retrieval/rank.rs` (`is_history` calls `select::is_history`; keep the doc comment and its tests green)
- Test: unit tests in `select.rs`

**Interfaces:** Produces
```rust
pub enum Class { Doc, History, Translation, Fixture, Generated }
pub fn classify(path: &str) -> Class   // first match wins in the order Translation, Fixture, Generated, History, Doc
pub fn is_history(path: &str) -> bool
pub fn is_translation_path(path: &str) -> bool
pub fn mostly_foreign_script(text: &str) -> bool   // >50 % of the first 4,000 chars' letters in one non-Latin script
```

- [ ] **Step 1: Write the failing tests**, table-driven, with the spec's values. `is_history` true: `CHANGELOG.md`, `docs/CHANGELOG-v2.md`, `HISTORY-1.2.rst`, `release-notes/3.0.md`, `docs/releasenotes/x.rst`, `changelog.d/123.fix.md`, `docs/releases/5.0.txt`, `packages/foo/CHANGELOG.md`, `docs/changelog-format.md` (a stem that starts with `changelog` is history; accepted); false: `docs/releasing.md`, `src/history_view.rs`, `docs/upgrading.md`, `docs/migration/v2.md`. `is_translation_path` true: `docs/ja/index.md`, `docs/zh-CN/a.md`, `docs/pt_BR/a.md`, `docs_src/translations/de/x.md`, `site/i18n/fr/y.md`, `README.ja.md`, `guide_zh.md`; false: `docs/en/index.md`, `docs/en-US/a.md`, `docs/index.md`, `docs/de-tails.md`. The list of two-letter codes is ISO 639-1 minus `en` and minus the common directory names `in`, `to`, `is`, `it`, `be`, `as`, `no`, `my`, `or`, `so`, `do`, `go`, `up`, `on`, `at`, `by`, `id`; a test pins that `docs/in/x.md` and `docs/go/x.md` are not translations (Italian, Norwegian, Icelandic, Belarusian and Indonesian pages are then caught by the `i18n`/`translations` folders or the content rule only). `Fixture` true: `test/fixtures/a.md`, `tests/data/x.md`, `src/__tests__/a.md`, `__snapshots__/x.md`, `clients/client-ec2/test/snapshots/req/a.md`, `testdata/a.txt`; false: `docs/testing.md`, `docs/testing/index.md` (a docs folder named `testing` is documentation), `contrib/tests.md`. `Generated` true: `docs/api/typedoc/classes/X.md`, `docs/_build/a.rst`, `site/node_modules/x/README.md`, `vendor/x/README.md`; false: `docs/api/index.md`. `mostly_foreign_script`: a Japanese paragraph true; an English page with one Chinese example word false; empty false.
- [ ] **Step 2: Run** `cargo test -p app --lib select` → FAIL.
- [ ] **Step 3: Implement.** Segment-wise matching (whole directory names, case-insensitive), no regexes beyond what `std` gives. A directory is a `Fixture` only when it is one of `fixtures`, `fixture`, `__fixtures__`, `__tests__`, `__snapshots__`, `snapshots`, `testdata`, `test_data`, `test-data`, `test`, `tests`, `spec`, `specs` **and** the path is not under a `docs`/`doc`/`documentation` segment that comes before it (so `docs/tests/…` stays documentation). Generated: `node_modules`, `vendor`, `third_party`, `_build`, `build`, `dist`, `site-packages`, `typedoc`, `apidocs`, `api-docs`, `javadoc`, `rustdoc`, `_site`.
- [ ] **Step 4: Run** the unit tests and `cargo test --test rank` (the old `is_history` cases still pass) → PASS.
- [ ] **Step 5: Commit** `feat(ingest): one path classifier for history, translations, fixtures and generated files`.

**Done when:** every listed case passes and `rank::is_history` has no second list of words.

### Task 3: Translations and fixtures leave the file list

**Files:**
- Modify: `src/ingest/git.rs` (`check_out_docs`, `doc_files`, `check_out_fallback`), `src/config/ingest.rs` (`INGEST_INDEX_TRANSLATIONS`, default `false`, for the operator who wants them), `src/ingest/pipeline.rs` (`stage`: content rule)
- Test: `tests/ingest_git.rs` (new cases beside the existing ones; look at how they build a local repository), `tests/ingest_selection.rs` (new)

**Interfaces:** Consumes `select::classify`, `select::mostly_foreign_script`. Produces: `Fetch.warnings` entries of the form `left out N translated files`, `left out N test or generated files`; a `Fetch` for a library with no English file keeps its translations (`kept the translated docs: the repository has no English ones`).

- [ ] **Step 1: Write the failing tests** with a local git repository fixture: (a) `docs/index.md`, `docs/ja/index.md`, `docs/de/index.md` → only `docs/index.md` is staged, warning counts 2; (b) `test/fixtures/x.md` is left out and counted; (c) `docs/locales/en.md` beside `docs/guide.md` in a library named `i18n-lib`: `docs/locales/…` is dropped, `docs/guide.md` kept, **and** if `docs/guide.md` did not exist the translated file stays with the "no English ones" warning; (d) a file `docs/guide.md` whose text is Japanese is dropped in `stage` by the content rule while the same text at `docs/guide.md` in a library whose every file is Japanese is kept; (e) `INGEST_INDEX_TRANSLATIONS=true` keeps all.
- [ ] **Step 2: Run** `cargo test --test ingest_selection` → FAIL.
- [ ] **Step 3: Implement.** Classify in `check_out_docs` before a path joins `doc_paths` (so nothing is checked out or counted), counting drops per class; the content rule runs in `stage` after parsing, skipping the file before `create!(Document …)`. Do the same in `check_out_fallback`'s listing. The "no English file" test is made on the post-filter list.
- [ ] **Step 4: Run** `cargo test --test ingest_selection --test ingest_git --test versions` → PASS.
- [ ] **Step 5: Eval.** `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json`: no metric drops; add the before/after row to `docs/eval/RESULTS.md`.
- [ ] **Step 6: Commit** `feat(ingest): leave translated pages and test fixtures out of the index`.

**Done when:** the five tests pass and the eval row shows no drop. fastapi's `docs/ja`, `de`, `fr`, `es`, `hi` pages are out when its repository is added to the scratch database; record the snippet count before and after in the commit.

### Task 4: Release history becomes a capped summary

**Files:**
- Modify: `src/ingest/pipeline.rs` (`stage`), `src/config/ingest.rs` (`INGEST_HISTORY_SNIPPETS`, default 40), `src/ingest/select.rs` (`pub fn newest_history(sections: &[SectionHead]) -> Vec<usize>`)
- Test: `tests/ingest_selection.rs`, unit tests in `select.rs`

**Interfaces:** Produces `INGEST_HISTORY_SNIPPETS` (usize; `0` indexes no history); `Staged` gains `history_kept: u64` and `history_dropped: u64`, recorded in the run's stats and one warning (`release history: kept 40 of 5,792 snippets`).

- [ ] **Step 1: Write the failing tests**: (a) a `CHANGELOG.md` of 100 version sections, newest first, stages 40 snippets and they are the first sections in file order; (b) the same file oldest first (`## 1.0.0` … `## 3.2.0`) keeps the last sections, decided by comparing the first and last numeric versions in the headings, falling back to file order when none parse; (c) two history files share the one budget, in path order; (d) a library of only a changelog stages 40 and does not fail; (e) `INGEST_HISTORY_SNIPPETS=0` stages none; (f) `docs/upgrading.md` is untouched by the cap; (g) a second run with the same files stages the same ids' content (the cap is deterministic).
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** in `stage`: after parsing a file whose `select::is_history(path)` is true, truncate `parsed.snippets` to the remaining budget by `newest_history`; a snippet's section is its title chain, which `ParsedDoc` already carries (read `crates/context9-parser` first).
- [ ] **Step 4: Run** `cargo test --test ingest_selection --test index_library_version` → PASS.
- [ ] **Step 5: Eval** with the version-upgrade set and the whole corpus; the new set must not drop on hit@5, MRR; row in `RESULTS.md`. The history token share falls (that is the point); it must not rise.
- [ ] **Step 6: Commit** `feat(ingest): keep the newest release sections, not every changelog line`.

**Done when:** a changelog-dominated library keeps its newest sections, and the eval rows show no drop.

### Task 5: Select instead of fail past the file caps

**Files:**
- Modify: `src/ingest/select.rs` (`pub fn select_files<T: HasPath>(files: Vec<T>, config: &Ingest) -> (Vec<T>, Vec<String>)`), `src/ingest/git.rs`, `src/ingest/source/mod.rs` (`check_caps` stays for the sources that do not select)
- Test: `tests/ingest_selection.rs`; update the existing test that expects an over-limit failure (`tests/ingest_git.rs`), saying why in the commit

**Interfaces:** Consumes `Class`. Produces the order: root README, then files under a `docs`/`doc`/`documentation`/`guide(s)`/`manual`/`website/docs` segment, then other README files, then everything else, each by depth then path; keeps the best that fit `max_files` and `max_total_bytes`, warns `kept 1,998 of 9,100 documentation files; left out the rest by depth` and names the top three folders left out.

- [ ] **Step 1: Write the failing tests**: (a) 2,500 files under `test/fixtures` plus 40 under `docs/` → the 40 are kept, no failure (fixtures are already dropped by Task 3, so this case checks the *second* line of defence with `INGEST_MAX_FILES=30`: the 30 best are `docs/` first); (b) 3,000 `packages/*/README.md` and no docs folder → the root README and the first 1,999 by depth, warning present; (c) bytes cap: files kept in order until the next would pass `max_total_bytes`; (d) zero usable files still fails with the existing message; (e) on-demand libraries (`ONDEMAND_MAX_FILES`) select too, they never fail on size alone.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**; call it from `fetch_git` after classification, so `OverLimit` from `doc_files` is no longer raised for files.
- [ ] **Step 4: Run** the ingest tests → PASS; re-run Task 1 step 6's four large repositories against the scratch database: react, webpack, aws-sdk-js-v3 index (aws-sdk-js-v3 may still hit `INGEST_MAX_LIBRARY_SNIPPETS` or the byte cap; record what it keeps).
- [ ] **Step 5: Eval** strict, row in `RESULTS.md`.
- [ ] **Step 6: Commit** `feat(ingest): when a repository has too many files, keep the docs, not fail`.

**Done when:** react, webpack and aws-sdk-js-v3 reach `served` on the scratch stack, with the commit message listing their snippet counts and warnings.

### Task 6: AsciiDoc and RDoc readers

**Files:**
- Create: `crates/context9-parser/src/adoc.rs`, `crates/context9-parser/src/rdoc.rs`
- Modify: `crates/context9-parser/src/{format.rs,lib.rs}` (`Format::Adoc`, `Format::Rdoc`, `from_path` for `adoc`, `asciidoc`, `asc`, `rdoc`), `src/ingest/git.rs` (`is_root_readme` accepts `.adoc` and `.rdoc`), `src/ingest/pipeline.rs` (skipped-format count)
- Test: unit tests in each reader; `tests/ingest_selection.rs`

**Interfaces:** Produces `Format::Adoc`, `Format::Rdoc` with `as_str()` `"adoc"`, `"rdoc"` (the `documents.kind` column is text; check its constraint in the migrations first and add a migration if it is an enum). A run records `skipped_formats: {ext: count}` in its stats and, when more than 5 doc-like files in unread formats (`.textile`, `.org`, `.pod`, `.wiki`) were skipped, a warning.

- [ ] **Step 1: Write the failing tests.** AsciiDoc: `= Title`, `== Section`, `=== Sub` become headings; `[source,java]` followed by a `----` block becomes a Java code snippet; `....` literal blocks are code without a language; `include::x.adoc[]` and `ifdef::`/`:attr:` lines are dropped, not emitted; `NOTE:` admonitions stay prose; `link:url[text]` and `xref:` become text; a file that is only includes yields no snippets and does not panic. RDoc: `= Title`, `== Section` headings; an indented block after a blank line is code; `+word+`/`<tt>` markup is plain text; `rake.1`-style man pages are not read. Fixtures are 20 to 40 lines each taken from spring-boot's and rake's real docs (trim to what the licence allows; both are Apache-2.0 and MIT).
- [ ] **Step 2: Run** `cargo test -p context9-parser` → FAIL.
- [ ] **Step 3: Implement** line-oriented readers producing the parser's existing `ParsedDoc` (reuse the Markdown reader's snippet builder for chunking and token counts; do not fork it). Hard limits: a line over 100,000 characters ends the file; nesting is not interpreted.
- [ ] **Step 4: Run** the crate tests and `cargo test --test ingest_selection` with a local fixture repository of 3 `.adoc` files → 3 documents.
- [ ] **Step 5: Index the real repositories** on the scratch stack: `ruby/rake` and `spring-projects/spring-boot`, record snippet counts (spring-boot was 6; rake failed) in the commit, and eval strict.
- [ ] **Step 6: Commit** `feat(parser): read AsciiDoc and RDoc`.

**Done when:** spring-boot reports well over its 6 snippets and rake is served, with the numbers in the commit message and no eval drop.

### Task 7: `library:prune-history` and `library:prune-translations`

**Files:**
- Create: `src/console/prune.rs`; modify `src/console/mod.rs`
- Test: `tests/library_prune.rs` (new)

**Interfaces:** Consumes `select::{is_history, classify}`, `Snippet`, `Document`, `LibraryVersion`. Produces
```rust
#[command("library:prune-history")]
pub async fn prune_history(slug: Option<String>, #[arg(long)] apply: bool, #[arg(long = "keep")] keep: Option<u64>, #[arg(long = "batch")] batch: Option<u64>, console: &mut Console) -> laravel::Result<()>
#[command("library:prune-translations")]   // same arguments except --keep
```
Default is a dry run: it prints, per library, snippets that would go and bytes (`sum(pg_column_size(s.*))`, sampled), and the total; `--apply` deletes. `--keep` is the per-library summary size (default `INGEST_HISTORY_SNIPPETS`), kept by the same `newest_history` as Task 4.

- [ ] **Step 1: Write the failing tests** (seed the demo corpus helper `seed_demo` plus extra documents): (a) dry run changes nothing and prints `would remove N snippets`; (b) `--apply` removes history snippets beyond the kept newest 40, deletes emptied documents, leaves `docs/upgrading.md`, and updates `library_versions.total_snippets`; (c) a second `--apply` prints `0` and changes nothing; (d) a version whose `generation` differs from its served one (staged) is skipped with a line; (e) a disallowed or taken-down library is skipped; (f) deletion is in batches of `--batch` (default 500 documents), each in its own transaction, so a simulated failure after the first batch leaves a state the next run finishes; (g) a library with only history keeps its newest 40, never zero; (h) the response cache for the library is invalidated (look at `retrieval::cache` for the generation key; a prune bumps what the key reads, or the test shows a stale answer and the task adds the bump); (i) it prints `freed N snippets (about M MB of rows; the file shrinks only after VACUUM FULL)`.
- [ ] **Step 2: Run** `cargo test --test library_prune` → FAIL.
- [ ] **Step 3: Implement.** Per served version: select candidate document ids by classifying `documents.path` in Rust (paths are not SQL-classifiable), delete `snippets` by `document_id` in batches, then `documents`; hold `pg_advisory_xact_lock` for the library as `stage` does so a run cannot interleave; set `lock_timeout` to 5 s per batch and report a busy library instead of waiting.
- [ ] **Step 4: Measure bytes** on a scratch database restored from the eval dump plus a changelog-heavy library (typescript-eslint, pandas or the Task 1 clone): record `pg_database_size` before, after prune, after plain `VACUUM snippets`, after `VACUUM (FULL) snippets` and the lock/ time of the last, in `docs/m7/PRUNE-MEASURED.md`.
- [ ] **Step 5: Run** the tests → PASS. **Step 6: Commit** `feat(console): library:prune-history and library:prune-translations`.

**Done when:** the nine tests pass and `PRUNE-MEASURED.md` says what the file does after each step.

### Task 8: `/api/v2/context` for a large library never answers 500

**Files:**
- Modify: `src/retrieval/search.rs` (`query_served`, its SQL), `src/http/handlers/context.rs`, `src/mcp_tools.rs`
- Create: `docs/m7/FASTAPI-500.md`
- Test: `tests/retrieval.rs`, `tests/statement_timeout.rs`

**Interfaces:** Produces `Degraded::Timeout` in `retrieval::search` (beside `Shed` and `Failed`): a statement cancelled by `DB_WEB_STATEMENT_TIMEOUT_MS` is retried once, in the same request, as full text alone with `candidates` quartered and a statement timeout of 3 s (`SET LOCAL statement_timeout`), and its answer is marked degraded (`shed::mark_lexical` does not apply: this is not an embedder shed; use the response's existing degraded marking).

- [ ] **Step 1: Reproduce (no code).** Build a scratch database shaped like production's fastapi: restore the eval dump, add fastapi through `library:add` (Tasks 3 and 4 already applied: if the corpus is then too small to reproduce, index it on the commit before Task 3, in a `git worktree` at `$SCRATCH/context9-m7-fastapi-tree`). Run the database in a container limited to 0.25 CPU and 1 GB with `shared_buffers=256MB`. Call `query-docs` with `language=Python` and `Depends` queries from MCP and REST, with and without `language`; record each status and time, then `EXPLAIN (ANALYZE, BUFFERS)` the two halves of the query from `search.rs` with the same `{query}`. Write the root cause into `docs/m7/FASTAPI-500.md` with the plan, timings and which of these it was: the 8 s cancel (the existing path answers `503 timeout` on REST and a generic error on MCP, which a client shows as "Server Error"), a full-text half ranking tens of thousands of matches (`ts_rank_cd` detoasts every `tsv`), or a panic. Language only changes the cache key and a rank multiplier (`rank::order`), so a `language`-only failure means the *uncached* path is the failing one.
- [ ] **Step 2: Write the failing tests** that fit the cause: (a) with a 1 s statement limit and a view that sleeps (the existing pattern in `tests/statement_timeout.rs`), a context request returns `200` with a degraded note and non-empty snippets from the fallback, on REST and on MCP `query-docs`; (b) when both attempts time out, REST returns `503` with the JSON error shape and MCP returns a tool error whose text is the plain `The library is busy; try again` (no stack, no query text), never an HTTP 500; (c) a query whose full text matches 60 % of a 20,000-row version completes within the bound (use `generate_series` rows; assert the planner's work with a row-count bound, not wall time); (d) `language=Python` and no language return the same snippet set when no snippet has a language (the cache key differs, nothing else).
- [ ] **Step 3: Run** → FAIL.
- [ ] **Step 4: Implement** the fix the cause calls for. If it is the full-text half: bound the ranked set (`ORDER BY ts_rank_cd` only over the first `RETRIEVAL_FTS_MAX_MATCHES`, default 5,000, ids chosen by the GIN, e.g. a `LIMIT` subquery before ranking) and keep the retry above as the safety net. The cause is the plan's input: do not guess it.
- [ ] **Step 5: Eval** strict; the bounded query must not drop a metric (the eval corpus's versions are far under 5,000 matches, so it should be identical: assert it by comparing returned lists question by question). Row in `RESULTS.md`.
- [ ] **Step 6: Commit** `fix(retrieval): a large library answers or degrades, never a 500`.

**Done when:** the root cause is written down with its measurements, the four tests pass, and the 20,000-snippet scratch fastapi answers `Depends` under `language=Python` in under 2 s on the 0.25 CPU container.

### Task 9: Failed libraries are retryable and free their place

**Files:**
- Modify: `src/models/library.rs` (`Library::counted`, `counted_on_demand`), `src/console/seed.rs` (`held`, `is_full`, the `--retry-failed` branch, `print_report`)
- Test: `tests/seed_command.rs`, `tests/ondemand_caps.rs`

**Interfaces:** `Library::counted()` excludes a library whose default version is `error` with `generation = 0`. `--retry-failed` re-checks the cap before queueing a retry and prints `{slug}: not retried, no place free` when full.

- [ ] **Step 1: Write the failing tests**: (a) a library left `queued` whose default version is `error` and was never served does not count; with `LIBRARY_CAP=3` and 3 such failures, `library:seed` adds up to the cap's worth of new libraries; (b) a library whose version errored on a *re-index* but has `generation > 0` still counts; (c) `--retry-failed` retries one when a place is free and refuses when not, with the printed line; (d) `--report` shows `failed` entries with the reason, and for a thin served library `thin: 228 .adoc files not read` (from Task 6's `skipped_formats`); (e) an on-demand failure also stops counting (`counted_on_demand`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** with one SQL fragment shared by both counts. **Step 4: Run** `cargo test --test seed_command --test ondemand_caps --test library_commands` → PASS. **Step 5: Commit** `fix(seed): a failed first run holds no place and can be retried`.

**Done when:** the five tests pass; `context9_libraries` (the gauge) agrees with `counted()` (assert in `tests/observability.rs`).

### Task 10: The per-library docs-site switch

**Files:**
- Create: `database/migrations/2027_01_02_100000_docs_site_switch.rs` (adds `libraries.docs_site_enabled boolean NOT NULL DEFAULT false` and `docs_site_licence text NULL`; follow the pattern of `2026_12_31_100000_docs_url_and_docs_folder.rs`)
- Modify: `src/models/library.rs`, `src/console/library.rs` (`library:docs-site`), `src/ingest/source/docs_site.rs`, `docs/SECURITY-MODEL.md` (R7), `docs/m6/DOCS-SITE.md`
- Test: `tests/library_commands.rs`, `tests/ingest_website.rs`

**Interfaces:** Produces `#[command("library:docs-site")] pub async fn docs_site(slug: String, #[arg(long)] enable: bool, #[arg(long)] disable: bool, #[arg(long)] licence: Option<String>, console: &mut Console)`. `enable` requires `--licence "<what you checked, where, when>"` (non-empty, at most 300 characters) and a `docs_url`; it stores both. The site supplement runs for a library when `DOCS_SITE_MAX_PAGES > 0` **or** `docs_site_enabled`; with the global `0` the per-library switch crawls up to `DOCS_SITE_LIBRARY_PAGES` (default 120). Operator libraries only.

- [ ] **Step 1: Write the failing tests**: enable without `--licence` refuses; enable on an on-demand library refuses; enable without a `docs_url` refuses and says how to set one (`library:add --docs-url`); enabled with global `0` crawls only that library (use the existing local website fixture); disable stops it at the next re-index; the switch survives `library:reindex` and a refresh; `library:list` (or the admin library page the repository already has) shows the licence note; the migration is additive (existing rows `false`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat(ingest): a docs-site switch per library, off until the operator records a licence check`.

**Done when:** with `DOCS_SITE_MAX_PAGES=0` no library crawls, and exactly the enabled one does.

### Task 11: Phase timings

**Files:**
- Modify: `src/observability/metrics.rs`, `src/retrieval/search.rs`, `src/http/handlers/context.rs`, `src/mcp_tools.rs`, `docs/ops/RUNBOOK.md` (Metrics)
- Test: `tests/observability.rs`, `tests/api_v2.rs`

**Interfaces:** Produces a `Server-Timing` response header on `/api/v2/context` (`total;dur=…, cache;dur=…, embed;dur=…, sql;dur=…, rank;dur=…`, milliseconds, only phases that ran) and a Prometheus histogram `context9_context_phase_seconds{phase}` with buckets `[0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5, 5, 10]`. No query text, no address.

- [ ] **Step 1: Write the failing tests**: an uncached request carries all five names and their sum is within 5 ms of `total` plus a small slack the test states; a cached one has `cache` and no `embed`/`sql`; `/metrics` lists the histogram with the four phases after one request; the header never contains the query (`a-secret-question`).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** with one `Instant` per phase around the cache lookup, `ai::embed_query`, the SQL, `rank::order` + `pack`. **Step 4: Run** → PASS. **Step 5: Commit** `feat(observability): time each phase of a context request`.

**Done when:** the header is present on a rehearsal-stack request and its phases sum to the total.

### Task 12: Measure where the 1.4 s and the 6 s go

**Files:**
- Create: `scripts/latency-probe.sh`, `docs/m7/LATENCY.md`
- Test: `bash -n scripts/latency-probe.sh`; `tests/deploy_files.rs` (`latency_probe_reads_only`: the script contains no `POST`, `PUT`, `DELETE`, `-X`)

**Interfaces:** `scripts/latency-probe.sh <base-url> <libraryId-file> [--cold]` issues `GET /api/v2/context` for each library with a unique query string per call (a counter suffix so nothing is cached), 30 calls per library, prints p50/p95/p99 of `total` and of every `Server-Timing` phase; `--cold` waits 15 minutes between calls to one library. Read-only.

- [ ] **Step 1: Write the failing test** (above), then the script. **Step 2: Run** against the rehearsal stack (`deploy/rehearse.sh up`, the eval dump restored, Postgres in a 0.25 CPU / 1 GB container as `scripts/capacity.sh` does, embeddings on OpenRouter with the owner's key supplied by the deployer, or Ollama and say so): record phase tables for a 10,000-snippet library, a 20,000-snippet one (Task 8's fastapi), cold (restart Postgres first) and warm, with Postgres at 0.25 CPU and at 1 CPU.
- [ ] **Step 3: Write `LATENCY.md`**: where the time goes for each of the four suspects (query embedding call, Neon's scale-up from 0.25 CU, cold pages, ranking/SQL), with the numbers, and the decision for each fix in Task 13. A suspect that the numbers clear is written as cleared, not fixed.
- [ ] **Step 4: Deployer's measurement** (a LAUNCH step, not run here): the same script against `https://context9.example.com`, its output pasted into `LATENCY.md` by the deployer; the plan's fixes are re-judged on it.
- [ ] **Step 5: Commit** `docs(m7): where an uncached context request spends its time`.

**Done when:** `LATENCY.md` assigns every part of the p95 to a phase with a measurement behind it.

### Task 13: The cheap latency fixes the numbers support

**Files (each only if Task 12 says so; delete the others from this task and say so in `LATENCY.md`):**
- Create: `src/retrieval/embed_cache.rs` (query-embedding cache keyed by sha256 of the normalised query and the embedding space, TTL `QUERY_EMBED_CACHE_SECONDS` default 86,400, stored in the application cache, nothing about the caller)
- Modify: `src/console/ops.rs` (`retrieval:warm`), `routes/console` schedule registration (look at how `alerts:check` is scheduled), `src/retrieval/search.rs` (query shape)
- Test: `tests/retrieval.rs`, `tests/embedding_reuse.rs`, `tests/observability.rs`

**Interfaces:** `retrieval:warm [--versions N]` runs every 5 minutes: for the `N` (default 20) default versions with the most `query_stats.queries` over 7 days, `SELECT pg_prewarm('snippets')` is **not** used (it loads the whole table); it reads each version's id, `tsv` and `embedding` through its own indexes with `SELECT count(*), sum(length(embedding::text)) … WHERE library_version_id = $1 LIMIT`-free index-only scans bounded by `statement_timeout = 5000`, and logs one line. Determine from Task 12 whether the extension `pg_prewarm` exists on Cloud's Postgres first; use plain reads if not.

- [ ] **Step 1: Write the failing tests** for what Task 12 selected. Embedding cache: the second identical query makes zero embedding calls (use `fake_embeddings` counters) and the answer is identical; a different space does not hit; the response with the cache has `embed` ≈ 0 in `Server-Timing`. Warm-up: the command exits 0 on an empty database, touches at most `N` versions, never writes, and is registered with the scheduler (test the schedule list). Query shape: the answer lists of the eval questions are identical before and after.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Eval** strict, row in `RESULTS.md`. **Step 6: Measure again** with Task 12's script and write the after-table into `LATENCY.md`; the target is uncached p95 under 1 s and cold p95 under 3 s at 0.25 CPU on the 10,000-snippet library, or the document says exactly what remains and what an owner option (minimum CU 0.5, about $19 a month) would buy.
- [ ] **Step 7: Commit** `perf(retrieval): <the fixes taken>`.

**Done when:** `LATENCY.md` has before and after tables and COSTS.md's p95 line (Task 16) can be written from them.

### Task 14: Seed in batches under 30 minutes, gated on size

**Files:**
- Modify: `src/console/seed.rs`, `src/config/seed.rs` (`SEED_MAX_MINUTES` default 25, `SEED_MAX_DB_BYTES` default 0 = off)
- Test: `tests/seed_command.rs`

**Interfaces:** `library:seed` gains `#[arg(long = "max-minutes")] max_minutes: Option<u64>` and `#[arg(long = "max-db-bytes")] max_db_bytes: Option<u64>`. After `max_minutes` the command stops *adding*, waits for what is in flight to finish only until the minute limit plus 3, and prints `stopped at the time limit: N added, M waiting; run it again to go on`. Before each add it reads `pg_database_size(current_database())` and, at or above `max_db_bytes`, prints `stopped at the size limit: <size> of <limit>` and adds nothing. It prints a heartbeat line every minute (the Commands tab ends a console session after 15 minutes without output).

- [ ] **Step 1: Write the failing tests** with a fake clock (the existing `Throttle` is the seam: read it): (a) at the time limit it adds no more and prints the resume line, and a rerun continues from the same entry with no duplicate; (b) a size limit below the current size adds nothing and says so; (c) `--max-minutes 0` means no limit; (d) in-flight runs are never abandoned or double-queued by a stop; (e) output appears at least every minute while waiting (assert the heartbeat with the fake clock).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS. **Step 5: Commit** `feat(seed): batches that end in time and stop at a size`.

**Done when:** the five tests pass and a rehearsal run of `--sample 10 --max-minutes 1` ends on time and resumes (record it in `docs/m7/SEED-RESUME.md`).

### Task 15: Node 22 on Cloud

**Files:**
- Modify: `docs/ops/LARAVEL-CLOUD.md` (Commands), `docs/ops/BUILD.md`, `package.json` (`engines`), `tests/deploy_files.rs`
- Test: `tests/deploy_files.rs` (`node_pin_matches_what_cloud_honours`)

**Interfaces:** Decision made by experiment on the implementer's machine (Node 26 installed under `$SCRATCH/context9-m7-node`): (A) `npm exec --yes --package=node@22 -- sh -c 'node -v && npm ci --audit false && npm run build'` as the build command's first line, which puts a Node 22 `node` first on `PATH` for the build; or (B) `engines` widened to `^22.18.0 || ^24.11.0 || >=26` and the docs say "Cloud's build ignores `.node-version`; it builds on Node 26 (the default for new environments) and `npm run build` is green there".

- [ ] **Step 1: Try both** in a scratch clone: record `node -v`, the exit code, the build time and whether `public/build` is identical (hash of the manifest) for 22 and 26 in `docs/m7/NODE.md`. Cloud's docs (2026-12-27) offer a Runtime setting for Node applications only, detected by `package-lock.json`; this repository is a Rust runtime, so the setting may not exist: the deployer looks at General Settings (Task 17 step) and records what it shows.
- [ ] **Step 2: Write the failing test** for the chosen outcome (A: the build command string in `LARAVEL-CLOUD.md` contains `--package=node@22` and `node -v`; B: `engines` contains `>=26`, the docs contain `ignores`). **Step 3: Implement. Step 4: Run** `cargo test --test deploy_files` and `npm ci && npm run build` → PASS. **Step 5: Commit** `fix(build): <A: run the build on Node 22 | B: record that Cloud ignores the pin>`.

**Done when:** the repository's docs say which of the two is true, with a measurement.

### Task 16: COSTS.md from the real mean, the eval close-out, the ledger

**Files:**
- Modify: `docs/COSTS.md`, `docs/eval/RESULTS.md`, `docs/ops/RUNBOOK.md` (Seeding: the batch recipe), `docs/m6/REVIEW-LEDGER.md` (add nothing; M7 has its own)
- Create: `docs/m7/{SUMMARY,REVIEW-LEDGER}.md`, `tests/m7_ledger.rs`
- Test: `tests/m7_ledger.rs`

- [ ] **Step 1: Write the failing test** `m7_ledger.rs` modelled on `tests/m6_ledger.rs`: every row of `docs/m7/REVIEW-LEDGER.md` names a test that exists or an accepted risk; the file lists the ten items of the brief.
- [ ] **Step 2: Rewrite COSTS.md's seeded-corpus section from production's numbers**, which the owner supplied and the deployer re-reads (a LAUNCH step: `SELECT count(*), pg_database_size(current_database()) FROM snippets`): 172 seed libraries and 44 owner packages, 340,000 snippets, 2.5 GB, so **about 7,350 bytes a snippet** in place of 11,185 and **about 2,900 snippets a seed library before pruning**; recompute the memory bound (1 CU is 4 GB) at that mean after Tasks 3, 4 and 7 using their measured reductions (history 16.9 % of snippets; translations, measured in Task 3), the corpus that fits, and the p95 line (1 s becomes the measured uncached p95 of Task 13). Keep the method and the table shapes; replace the assumed with the measured and label each. State the result plainly even if 260 does not fit.
- [ ] **Step 3: The final eval**: `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json --out eval/runs/m7-final.json` on the finished branch, the whole-branch table (before/after for every metric and the version-upgrade set) in `RESULTS.md` and `SUMMARY.md`.
- [ ] **Step 4: Run** the whole check set (fmt, clippy, `cargo test --workspace`, npm checks, `scripts/public-scan.sh --tree`, `cargo deny check`) and record the counts. **Step 5: Commit** `docs(m7): costs from production's real mean, the eval close-out, the ledger`.

**Done when:** no COSTS.md figure in the seeded-corpus section is the M6 sample's unless labelled so, and the final eval shows no drop.

### Task 17: The owner's launch list and the independent review

**Files:**
- Create: `docs/ops/LAUNCH-M7.md`
- Modify: `docs/ops/LAUNCH.md` (a line at the top pointing to it), `docs/ops/RUNBOOK.md`

`LAUNCH-M7.md` opens with the line the M6 one has: **performed by the owner/deployer only; the implementer runs none of it.** Its steps, each with who, where, the exact command, the output that means success and what to do if not:

1. Deploy the branch after it is merged (`context9-server migrate --force` runs the docs-site migration); check `/ready`.
2. Read production's numbers (snippets, database size, per-library snippet counts) into `docs/m7/PROD-BEFORE.md`; read `General Settings → Runtime` and note whether a Node version is offered (Task 15).
3. **Snapshot first**: note the time for point-in-time restore (the only backup) and confirm the restore window in the Cloud dashboard.
4. `context9-server library:prune-history` (dry run), read the total, then `--apply` in batches, a library at a time for the three biggest (typescript-eslint, pandas, sqlalchemy), then the rest; stop on any error.
5. `context9-server library:prune-translations`, same way (fastapi first); then re-check `/api/v2/context?libraryId=/fastapi/fastapi&query=Depends&language=Python`.
6. Size: if `pg_database_size` did not fall, choose: leave it (room is reused by the next seeds), or `VACUUM (FULL) snippets;` in a quiet hour per `PRUNE-MEASURED.md`'s lock and disk figures.
7. Re-index the libraries whose failures Tasks 5 and 6 fix: `library:reindex` for react, webpack, aws-sdk-js-v3, rake, spring-boot, then `library:seed --retry-failed`.
8. Run `scripts/latency-probe.sh` against production and paste the tables into `LATENCY.md`; decide the owner options (minimum CU) with the price.
9. Resume seeding: set `SEED_MAX_DB_BYTES` to 90 % of 1 CU's 4 GB (3,865,470,566), run `context9-server library:seed --limit 40 --max-minutes 25` repeatedly (each ends with a resume line) until `stopped at the size limit` or `stopped at the cap`, reading the size, p95 and OpenRouter balance after each; the target is 260, the stop is the size.
10. Per-library docs sites, only after a licence check: `library:docs-site <slug> --enable --licence "<note>"` then `library:reindex <slug>`.
11. Re-read COSTS.md's figures against the production numbers and correct them.

After Task 17's commit, **one independent review on Opus** (a fresh agent; it receives the diff, this plan's Decisions and Review Focus, and `docs/m7/*`, not this author's conclusions): it runs the Review Focus tests, the strict eval, and attacks Tasks 3, 4, 5, 7, 8 and 14, then returns findings ranked by severity; every finding is fixed or recorded in `docs/m7/REVIEW-LEDGER.md` with the owner's decision needed.

- [ ] **Step 1: Write the failing test** `launch_m7_lists_every_production_step` in `tests/m7_ledger.rs`: the file has 11 numbered steps, each containing a fenced command or the word `dashboard`, and states it is not run by an agent. **Step 2–3: Run, write.** **Step 4: Dispatch the review**, fix, re-run the checks. **Step 5: Commit** `docs(ops): the milestone 7 launch list`.

**Done when:** the review's findings are closed or ledgered, and nothing was pushed.

---

## Self-review

- **Brief coverage:** item 1 → Tasks 2, 4, 7; 2 → 2, 3, 7; 3 → 8; 4 → 1, 5, 9 (and 6 for rake); 5 → 6, 10; 6 → 11, 12, 13; 7 → 14, 16, 17; 8 → 15; 9 → Global Constraints, 17.
- **Names** defined once: `select::{Class, classify, is_history, is_translation_path, mostly_foreign_script, newest_history, select_files}`, `INGEST_HISTORY_SNIPPETS`, `INGEST_INDEX_TRANSLATIONS`, `library:prune-history`, `library:prune-translations`, `library:docs-site`, `retrieval:warm`, `--max-minutes`, `--max-db-bytes`, `SEED_MAX_DB_BYTES`.
- **Tests that change an existing expectation** (the over-limit failure of Task 5, Task 2's widened `is_history`) are named in their tasks.
