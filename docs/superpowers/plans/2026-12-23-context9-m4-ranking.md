# context9 M4 (Ranking Quality) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Answers from `query-docs` and the order of `resolve-library-id` get measurably better, and every change says by how much: an eval harness over real questions comes first, and each later task shows its before/after numbers in its done-when.

**Architecture:** An `eval/` directory holds the corpus (libraries pinned to tags), the questions (expected documentation sections) and the resolution cases; `eval:run` replays the questions through `retrieval::query_context` against a database of its own and reports hit@k, recall@k, MRR, answer token waste, duplicate and changelog token shares, and latency; two offline test files (`tests/eval_*.rs`, fake embeddings and recorded registry answers) run the same metrics in CI. Ranking moves from SQL into a small Rust stage (`src/retrieval/rank.rs`) that takes the fused candidates, collapses sections, down-weights release history, applies tuned weights, and only then packs to the token budget. Library ranking gets a stored, query-independent trust score that also drives the High/Medium/Low "Source Reputation". The cross-encoder reranker, HNSW and LLM enrichment are each built or run as a measured experiment and kept only when the eval says they pay off; if not, they are removed or left off, and the numbers are written down.

**Tech Stack:** Rust 1.99 / edition 2024, `laravel-rust` 0.5 (`database-postgres`, `ai`), Postgres 17 + pgvector, Ollama (`nomic-embed-text`, optional chat model). No new crate dependency (`serde_json`, `sha2`, `globset` are already in `Cargo.toml`).

**Spec:** `docs/PLAN.md` §6 M4 (T26–T30) and §7 (decisions 4, 10), `docs/CONTRACT.md` (the shapes this must keep), `docs/superpowers/plans/2026-12-23-context9-ondemand-ingestion.md` (format, and the code this extends), and the review history: `/tmp/context9-m3-review-report/report.md`, `/tmp/context9-od-review-report/report.md` (including "Re-review", findings N1–N7). The findings this plan must fix are restated under [Problems and the number each is tied to](#problems-and-the-number-each-is-tied-to), so the implementer needs neither report.

**Base:** branch `on-demand-ingestion` (milestone 3 plus on-demand ingestion and the JSON-404 fix, head `85affa8`); this branch is cut from it.

## Global Constraints

- Rust 1.99, edition 2024; `laravel-rust = "0.5"`; the app crate's `[lib] name = "app"`. No new crate dependency; no "Context7" branding in user-visible text; the compatibility surface keeps its shape (`resolve-library-id`, `query-docs`, `/api/v2/libs/search`, `/api/v2/context`; new routes and tools are additions).
- Laravel Rust APIs come from the docs bundled with the crate: `~/.cargo/registry/src/*/laravel-rust-0.5.0/docs/*.md`. Read the doc named in each task first; never guess from PHP Laravel or other Rust frameworks. Docs used: `console.md` (Arguments and options: `Vec<T>` repeats, `Option<T>`), `configuration.md` (Your own configuration sections), `testing.md` (Refreshing the database, Fakes), `http-client.md` (Faking responses, Timeouts), `migrations.md`, `schema.md` (vector columns, `vector_index`), `queries.md` and `database.md` (`db::query!`), `rate-limiting.md`, `scheduling.md`, `validation.md`, `requests.md`, `ai.md`, `cache.md`.
- Follow `AGENTS.md` and the skills under `.agents/skills/` for the area you touch (`database-and-models`, `testing-laravel-rust-apps`, `validation-and-input`, `writing-laravel-rust-apps`). Lean handlers, domain names, comments only for a non-obvious why, `ponytail:` comments for deliberate corner-cuts that name the ceiling.
- **Tests wipe the database they run against** (`app::testing::configure()` calls `refresh_database()`). Never point `DATABASE_URL` at the demo stack (compose project `context9`, Postgres on 5432, server on 8091) or at the eval database below. Test database, own container, throwaway:
  `docker run -d --name context9-m4-test-pg -p 127.0.0.1:55460:5432 -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9_test --tmpfs /var/lib/postgresql/data pgvector/pgvector:pg17`
  `export DATABASE_URL=postgres://postgres:password@127.0.0.1:55460/context9_test CARGO_TARGET_DIR=/tmp/context9-m4-target TMPDIR=/tmp`
  (a target directory of this worktree's own: a shared one gives stale artifacts and ICEs). Do not touch the demo stack: no restart, no signal, no use of its Postgres, Ollama or worker. All scratch under `/tmp/context9-m4-*`; delete what you created when done and report it.
- Baseline: run `cargo test --workspace` before Task 1 and record the passed/ignored counts (the base had 485 passed, 2 ignored). A task never lowers the passed count.
- Every task ends green on `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`, then the ai-slop-cleaner pass over the files it touched, then a commit.
- **Eval rule.** A ranking task's done-when names the metric it must move and the metrics that must not drop. "Not drop" means: on the holdout split, hit@5 and MRR each lose at most 0.01 against the previous row of `docs/eval/RESULTS.md`. Each such task appends its row (before, after, the command, the corpus version) to `docs/eval/RESULTS.md` in the same commit as the change. A default value in `.env.example` or config changes only in the task whose numbers justify it.
- Untrusted input as in M2/M3 and on-demand: question files and fixtures are ours, but everything the retrieval stage reads from the database (titles, paths, content) is owner-written text; the new code never panics on it and never logs it.
- The repo stays private/local: commit on this branch, no push, no remote.
- Out of scope: accounts and per-key limits, the moderation web UI, the web UI for feedback (M5; a console view is built here), code tools, diff/upgrade guides, website crawling on demand.

## Problems and the number each is tied to

| # | Observed problem | Fixed in | Eval number (before → after, written to `docs/eval/RESULTS.md`) |
| --- | --- | --- | --- |
| P1 | One section shows up as both its code snippet and its prose snippet ("The Salt" four times in one itsdangerous answer) | Task 8 | `duplicate_token_share` (tokens in a snippet whose section already appeared earlier in the answer) → 0.00; hit@5, MRR not down |
| P2 | Changelog and release-note sections fill the end of answers | Task 9 | `history_token_share` on non-version questions → under 0.05; hit@5 of `version`-kind questions not down |
| P3 | `resolve-library-id` lists `/vuejs/core` before `/vuejs/router` for `vue-router` (stars before title match) | Task 11 | `resolve_top1` on `eval/resolve.json` |
| P4 | A starred on-demand library outranks an operator library of the same name | Task 11 | same, case group `operator-vs-ondemand` |
| P5 | "Source Reputation" is Unknown for everything | Task 10 | share of results with a class other than Unknown: 0 → 1.0; class of each fixture library as expected |
| P6 | On-demand picks `regex` → oracle/graal and `rspec` → rust-rspec/rspec; a hand alias list covers only 18 names | Task 12 | `resolve_wrong` (a repository other than the expected one) over the recorded set → 0, with the alias list deleted |
| P7 | django's docs are `.txt` reST and are skipped (20 snippets) | Task 6 | django questions' hit@5 and the django snippet count |
| P8 | `LICENSE-THIRD-PARTY` counts as the project's licence | Task 5 | `eval:check` licence column equals `libraries.json` for every corpus library; unit cases |
| P9 | LLM enrichment is built, off, undecided | Task 14 | hit@5 / MRR with and without it, and its cost |
| P10 | Reranker and HNSW are planned but unproven | Tasks 15, 16 | hit@5 / MRR / p95 latency with and without; p95 at 100k snippets |

## Decisions this plan makes

(So the implementer does not need to ask.)

1. **The unit of judgement is a documentation section, not a snippet row.** A question expects `{path, heading?}` pairs; a returned snippet satisfies one when its `source_file` equals `path` and, if `heading` is given, its `title` contains it (case-insensitive). Re-chunking, re-embedding and merging never invalidate a question.
2. **The corpus is pinned and lives in its own database.** Every library in `eval/libraries.json` is indexed at a release tag, never a branch tip, into a database and an Ollama that only the eval uses (`scripts/eval-stack.sh`). Reproducible numbers beat fresh docs. Corpus-changing tasks (Task 6) re-baseline; the table says which corpus version each row ran on.
3. **Tune on one split, report on both.** A question belongs to the holdout split when the first byte of `sha256(id)` mod 5 is 0, else to the tune split. Sweeps (Task 13) choose on tune and must hold on holdout; this stops tuning to the questions.
4. **Section identity** is `(document_id, title)` of the snippet (title is the nearest heading). A section keeps its best-ranked snippet, and `RETRIEVAL_PER_SECTION` (default 1) lets a second one through if Task 8's eval prefers 2. Merging text of two snippets is not done: the code snippet already carries the paragraph before it as its description.
5. **Release history** is a document whose path has a segment or file stem (case-insensitive, extension ignored) in `changes, changelog, history, news, releases, release-notes, release_notes, whatsnew, whats-new`. A **version question** is a query matching `\b(changelog|release notes?|what'?s new|changed in|breaking changes?|deprecat\w*|migrat\w*|upgrad\w*|since v?\d|v?\d+\.\d+)`, case-insensitive. History snippets of other questions get their fused score multiplied by `RETRIEVAL_HISTORY_WEIGHT`.
6. **Trust score** is stored (`libraries.trust_score`, 0–10), query-independent and recomputed on every finalize and daily: `3·stars + 2·provenance + 2·freshness + 1.5·snippets + 1.5·feedback`, each factor in [0,1]: `stars = min(1, ln(1+stars)/ln(50001))` (0 when unknown); `provenance` = 1.0 for an operator library or one a registry names, 0.4 for one found by GitHub search or by ID; `freshness` = 1.0 within 90 days of `last_indexed_at`, falling linearly to 0 at 730 days; `snippets = min(1, ln(1+total_snippets)/ln(1001))`; `feedback` = 0.5 until a library has 5 ratings, then `(mean/5·n + 0.5·5)/(n+5)`. **Exact slug and title match are not part of the trust score**: they are query-dependent, so they decide a tier in the ranking (Task 11) before trust does. Source Reputation keeps `format.rs`'s thresholds (High ≥ 7, Medium ≥ 4, Low ≥ 0); it was Unknown only because nothing wrote the score.
7. **Library order** for `resolve-library-id`: tier (0 when the asked name is the library's ID segment or title, `name::is_match`; else 1), then operator libraries before on-demand ones, then `trust_score` descending, then name similarity, then id. Stars no longer decide anything by themselves.
8. **Registry pick** (replaces the alias list): candidates are the repositories the registries name on an allowed host; those whose repository name equals the asked name (`name::names_id`) come first; unknown stars count as 0 and a winner then needs at least `ONDEMAND_MIN_STARS_SEARCH`; the winner needs at least twice the runner-up's stars; otherwise no answer. A wrong pick is worse than "unknown", so the eval counts them separately.
9. **reST in `.txt`**: a `.txt` file is reST when it lies under a directory whose Sphinx `conf.py` sets `source_suffix` to include `.txt` (string, list or dict form), or under a root-level `docs/` or `doc/` whose `index.txt` or `contents.txt` starts like reST (an underlined title or a `.. ` directive). Nothing else changes: `.txt` stays unindexed everywhere else.
10. **Licence files**: a file counts only when its name has a licence word and no notice word (`third`, `party`, `notice`, `notices`, `dependencies`, `bundled`, `vendor`) and no code extension (`js`, `ts`, `py`, `rs`, `json`, `html`, `css`).
11. **Experiments are kept only on evidence.** Reranker: kept if, on all questions, hit@5 or MRR rises by at least 0.03 and p95 query latency rises by at most 1000 ms on the eval machine. HNSW: kept if at 100k snippets in one version its p95 is at least 2× lower, its top-50 recall against the exact scan is at least 0.95, and the eval does not drop. Enrichment: on by default (still a flag) only if hit@5 or MRR rises by at least 0.02, nothing drops, and indexing cost stays under 3× the cost without it. If a gate fails the code is removed (a `git revert` of the experiment's commits, plus a forward migration where a column was added), and `docs/eval/DECISIONS.md` records the numbers. The pre-M4 expectation is that the corpus (tens of thousands of snippets at most, one version of django being the largest) is too small for the reranker and HNSW to pay off; the plan does not assume it, the eval decides.
12. **Feedback** is anonymous (PLAN §7.6), off by default (`FEEDBACK_ENABLED=false`), takes the upstream client's body (`libraryId`, `score` 0–5, optional `issue`, `tool`, `query`, `comment` 1–1000), stores no query text (privacy, as `query_stats`), and is limited per client network. A console command is the moderator view; the web view is M5.

## Review Focus

Failure modes the brief implies that no feature task would otherwise test. Each has a test in the owning task.

1. A question whose expected path is missing from the index (typo, moved file): `eval:check` fails loudly; `eval:run` never scores it as a ranking miss (Tasks 2, 3).
2. Hostile or odd owner text in titles and paths: a title of 10,000 characters or with control characters, a path `CHANGES.rst` inside a `docs/` tree, a heading "Changelog" in a non-history file; none panics, none changes section identity (Tasks 8, 9).
3. A `version` question must still find the changelog: down-weighting never hides history from "what changed in 2.0" (Task 9).
4. A library whose every snippet is history (a repo with only `CHANGES.md`) still answers; weights multiply, they never filter (Task 9).
5. Trust edge cases: no stars, no `last_indexed_at`, zero snippets, one rating, 10,000 ratings of 0, a rating flood from one network; the score stays in [0,10] and never `NaN` (Tasks 10, 17).
6. A Sphinx `conf.py` that is huge, binary, or unparseable, or claims `.txt` under a path that holds a symlink: ignored with a warning, never a failed run (Task 6).
7. `resolve-library-id` with a name two registries disagree on, with GitHub rate-limited (unknown stars), and with a name no registry knows: the answer is a correct library or none, never a wrong one (Task 12).
8. Reranker down, slow, answering garbage (wrong count, `NaN`, out-of-range index): the unreranked order is served, and the call is never slower than its timeout (Task 15).
9. Feedback for a library that does not exist, for a pending on-demand library, with a 1 MB body, with a control character in the comment: refused or stored safely, never 500 (Task 17).

---

## File Map

```
eval/libraries.json                       corpus: slug, repo, tag, expected licence                         (T1)
eval/questions/<library>.json             questions and expected sections, one file per library            (T3)
eval/resolve.json, eval/resolve-index.json   resolution cases; libraries the ranking cases run against        (T4)
eval/resolve-baseline.json                numbers the offline resolution tests assert                       (T4)
scripts/eval-stack.sh                     own Postgres + Ollama for the eval; up | index | down             (T1)
scripts/record-resolve.sh                 records registry and GitHub answers into tests/fixtures/resolve   (T4)
src/eval/mod.rs, question.rs, metrics.rs, run.rs     question loading, metrics, the runner                  (T2)
src/console/eval.rs                       eval:run, eval:check                                              (T2)
src/config/retrieval.rs                   Retrieval section: RETRIEVAL_* weights                            (T7)
src/retrieval/rank.rs                     Ranked, weigh, collapse_sections, is_history, is_version_query    (T7–T9)
src/retrieval/trust.rs                    trust score, reputation class                                     (T10)
src/retrieval/rerank.rs                   cross-encoder client (kept only if Task 15's gate passes)         (T15)
src/ingest/license.rs                     is_file                                                            (T5)
src/ingest/git.rs, crates/context9-parser/src/format.rs   reST in .txt                                     (T6)
src/ondemand/source.rs, registry.rs       pick rule, Via, no alias list                                      (T12)
src/http/handlers/feedback.rs, src/models/feedback.rs, src/console/feedback.rs    feedback               (T17)
database/migrations/2026_12_28_*.rs       found_via + benchmark_score (T10), feedback (T17), enrich removal (T14, if dropped)
tests/eval_*.rs, tests/rank.rs, tests/trust.rs, tests/license.rs, tests/ingest_rst_text.rs, tests/feedback.rs
tests/fixtures/resolve/<name>/*.json      recorded registry answers                                          (T4)
docs/eval/{README,RESULTS,DECISIONS}.md   how to run, every before/after row, every keep/drop decision      (T1, all, T18)
docs/{PLAN,CONTRACT,QUICKSTART}.md, .env.example                                                             (T18)
```

Order: 1 → 2 → 3 → 4 first (nothing ranks without a measurement). 5 and 6 need 3. 7 needs 3. 8 and 9 need 7. 10 needs 4. 11 needs 4, 10. 12 needs 4. 13 needs 6, 8, 9. 14, 15, 16 need 13. 17 needs 10. 18 last. Tasks 4, 5, 10, 11, 12 can run beside the retrieval tasks.

---

### Task 1: The eval corpus and its own stack

**Files:**
- Create: `eval/libraries.json`, `scripts/eval-stack.sh`, `docs/eval/README.md`, `docs/eval/RESULTS.md`, `tests/eval_corpus.rs`
- Modify: `.gitignore` (`eval/runs/`)

**Interfaces:**
- Produces: `eval/libraries.json` = `[{"slug": "/pallets/itsdangerous", "repo": "pallets/itsdangerous", "ref": "<release tag>", "license": "BSD-3-Clause"}, …]`. `scripts/eval-stack.sh up|index|down|env`: `up` starts container `context9-eval-pg` (`pgvector/pgvector:pg17`, 127.0.0.1:55461, data `/tmp/context9-eval-data/pg`) and `context9-eval-ollama` (127.0.0.1:55462, models in `/tmp/context9-eval-data/ollama`, pulls `nomic-embed-text`), then runs `migrate`; `index` runs `library:add <repo> --ref <ref> --sync` for each library not yet present (skips an existing slug); `env` prints the `export` lines (`DATABASE_URL=…55461/context9_eval`, `EMBEDDINGS_URL=http://127.0.0.1:55462/v1`, `INGEST_WORK_DIR=/tmp/context9-eval-data/ingest`, `ONDEMAND_ENABLED=false`); `down` stops both and keeps the data.
- The corpus (≥ 12 libraries, all small enough to index in minutes except django): the seven the demo serves (`pallets/itsdangerous`, `alexeyraspopov/picocolors`, `hukkin/tomli`, `psf/requests`, `django/django`, `serde-rs/serde`, `pallets/markupsafe`) plus five or more small ones with real docs: `pallets/click`, `tj/commander.js`, `chalk/chalk`, `sindresorhus/ky`, `BurntSushi/ripgrep` (substitute an equally small library if a repository has no usable tag or no docs; the list must hold at least one reST repo, one Markdown-only repo, one README-only repo and one with a `CHANGELOG`/`HISTORY` file). Each `ref` is the newest release tag when you write the file; record the date in `docs/eval/README.md`.
- Read before coding: `docs/DEMO.md` ("Run it"), `queues.md` is not needed (`--sync`).

- [ ] **Step 1: Write the failing test** `tests/eval_corpus.rs` (no database): reads `eval/libraries.json` via `env!("CARGO_MANIFEST_DIR")` and asserts `corpus_is_pinned_and_unique`: at least 12 entries, every `slug` is `/{owner}/{name}` lowercase and equals `repo` lowercased with a leading slash, slugs are unique, every `ref` is non-empty and not `main`, `master`, `HEAD` or `latest`, every `license` is a key `app::ingest::license::known` accepts (it returns `Some`).
- [ ] **Step 2: Run to see it fail:** `cargo test --test eval_corpus` → FAIL (no file).
- [ ] **Step 3: Write `eval/libraries.json`** and `scripts/eval-stack.sh` (`set -euo pipefail`, `bash -n` clean, no `/tmp`, containers named as above, refuses to run if port 55461 or 55462 is taken by something else). `docs/eval/README.md`: the stack commands, the pinned-tag rule, the cost warning below. `docs/eval/RESULTS.md`: an empty table with the columns `date | task | corpus | split | metric | before | after | command`.
- [ ] **Step 4: Run:** `cargo test --test eval_corpus` → PASS; `bash -n scripts/eval-stack.sh` exits 0.
- [ ] **Step 5: Index the corpus once** (manual, not in CI): `scripts/eval-stack.sh up && eval "$(scripts/eval-stack.sh env)" && scripts/eval-stack.sh index`. Cost warning for the README: on a laptop CPU the embedder does about 1.3 s per snippet, so django (about 700 `.txt` files once Task 6 lands) takes hours; run it overnight, or use a native Ollama with Metal by pointing `EMBEDDINGS_URL` at it, and raise `INGEST_MAX_LIBRARY_SNIPPETS` if the run stops at the cap. Embedding reuse makes later re-indexes cheap.
- [ ] **Step 6: Commit** `feat(eval): a pinned corpus and an eval stack of its own`.

**Done when:** `scripts/eval-stack.sh index` leaves every library of `eval/libraries.json` with a finalized default version in `context9_eval`, `tests/eval_corpus.rs` is green, and `docs/eval/README.md` says how to repeat it.

---

### Task 2: Question format, metrics and `eval:run`

**Files:**
- Create: `src/eval/{mod,question,metrics,run}.rs`, `src/console/eval.rs`, `tests/eval_metrics.rs`
- Modify: `src/lib.rs` (`pub mod eval;`), `src/console/mod.rs` (`mod eval;`)

**Interfaces:**
- Produces (`app::eval`):
  - `question::Question { id: String, library: String, query: String, kind: Kind, language: Option<String>, version: Option<String>, expect: Vec<Expected> }`, `Kind { Howto, Api, Concept, Troubleshoot, Version }` (serde lowercase), `Expected { path: String, heading: Option<String> }`; `question::load(dir: &Path) -> laravel::Result<Vec<Question>>` reads every `*.json` as `{"library": "/o/n", "questions": [...]}` (the file's library fills `Question.library`), rejects duplicate ids; `question::split(id: &str) -> Split { Tune, Holdout }` per Decision 3.
  - `metrics::Judged { rank_of_first_hit: Option<usize>, found: usize, expected: usize, tokens: i64, relevant_tokens: i64, duplicate_tokens: i64, history_tokens: i64, latency_ms: u64 }` per question; `metrics::judge(question: &Question, answer: &[ContextSnippet], latency_ms: u64) -> Judged`; `metrics::Summary { questions, hit_at_1, hit_at_3, hit_at_5, hit_at_10, recall_at_5, mrr, token_waste, duplicate_token_share, history_token_share, p50_ms, p95_ms }` (all `f64` except counts) and `Summary::from(&[Judged])`; `history_token_share` counts only questions whose kind is not `Version`.
  - `run::run(questions: &[Question], tuning: &Retrieval, budget: u32) -> laravel::Result<Report>` (`Retrieval` arrives in Task 7; until then `run` takes no tuning argument and Task 7 adds it), `Report { summary: Summary, by_library: BTreeMap<String, Summary>, by_kind: BTreeMap<String, Summary>, by_split: BTreeMap<String, Summary>, questions: Vec<QuestionResult> }` (serde; `QuestionResult` has the id, rank, found, tokens, the `source_file` and `title` of each returned snippet).
  - Commands: `eval:run {--questions eval/questions} {--out PATH} {--baseline PATH} {--max-drop 0.02} {--library SLUG} {--split all|tune|holdout} {--budget 5000}` prints a Markdown table and writes the JSON report; with `--baseline` it exits non-zero when hit@5 or MRR fell by more than `--max-drop` overall or for any library with at least 8 questions. `eval:check {--questions eval/questions}` fails when any question's `library` is not an active library, or an expected `path` is not the path of a document of that library's default version, or an expected `heading` matches no snippet title of that document; it lists every failure.
- Read before coding: `console.md` (Arguments and options, Writing output), `models.md`, `queries.md`.

- [ ] **Step 1: Write the failing tests** `tests/eval_metrics.rs` (no database), all over hand-built `ContextSnippet`s:
  - `first_hit_rank_and_recall`: expected `[{path:"a.md", heading:"Salt"}, {path:"b.md"}]`, answer has the `b.md` snippet at position 2 and none for `a.md`: `rank_of_first_hit == Some(2)`, `found == 1`, `expected == 2`.
  - `heading_match_ignores_case_and_needs_the_path`: a snippet titled "The Salt" in `a.md` satisfies `heading: "salt"`; the same title in `other.md` does not.
  - `waste_counts_tokens_outside_expected_sections`: two snippets of 100 and 300 tokens, only the first matches: `relevant_tokens == 100`, `tokens == 400`, summary `token_waste == 0.75`.
  - `duplicates_are_counted_once_per_repeat`: three snippets of one `(path, title)`, 50 tokens each: `duplicate_tokens == 100`.
  - `history_share_skips_version_questions`: a `CHANGES.rst` snippet counts in a `Howto` question and not in a `Version` one.
  - `mrr_is_zero_for_a_miss_and_one_over_rank_otherwise`; `summary_of_nothing_is_zero_not_nan`.
  - `split_is_stable`: `question::split("itsdangerous-salt-1")` equals itself across calls and about one in five of 1,000 generated ids lands in `Holdout` (between 150 and 250).
- [ ] **Step 2: Run to see it fail:** `cargo test --test eval_metrics` → FAIL (no module).
- [ ] **Step 3: Implement** `question.rs`, `metrics.rs` (pure), `run.rs` (calls `retrieval::query_context(&ContextRequest { library_id, query, language, version }, budget)`; a `NotFound` outcome is a question with an empty answer, never an error; time each call with `std::time::Instant`), and the two commands.
- [ ] **Step 4: Run:** `cargo test --test eval_metrics` → PASS.
- [ ] **Step 5: A database test** `tests/eval_run.rs`: seeds one library with three snippets (axis embeddings and `fake_query_embeddings` as `tests/retrieval.rs` does), one question file in a temp dir; `eval:run` over it reports `hit_at_1 == 1.0`; a question naming a path that is not indexed makes `eval:check` fail naming the question id, and `eval:run --baseline` with a baseline whose hit@5 is 0.1 higher exits non-zero (assert through the function behind the command, not a subprocess).
- [ ] **Step 6: Commit** `feat(eval): metrics, question loading and eval:run`.

**Done when:** the metric tests pass, `eval:run` and `eval:check` run against `context9_eval` (empty question set prints a table of zeros without crashing), and a deliberately wrong expected path makes `eval:check` fail.

---

### Task 3: The question set and the baseline

**Files:**
- Create: `eval/questions/*.json` (one per library), `tests/eval_questions.rs`
- Modify: `docs/eval/RESULTS.md`, `docs/eval/README.md`; Create `eval/baseline.json` (the report of this task's run, committed)

**Interfaces:**
- Consumes: `question::load`, `eval:check`, `eval:run` (Task 2), the indexed corpus (Task 1).
- Produces: the question files. Authoring rules (put them in `docs/eval/README.md`):
  - Written by us from the pinned docs; no text copied from Context7 or from any question set. Phrase each as an agent would ask it while coding ("How do I sign a value with a salt so two signers never accept each other's tokens?"), so at most half of the questions may reuse words of the heading they expect.
  - At least 9 questions per library, at least 110 in all, over at least 12 libraries; at least 10 of `version` kind (their expected sections are in changelog or release-note files, e.g. "What changed in itsdangerous 2.0?"), at least 20 that need a code block (`Api`/`Howto`), at least 5 `Troubleshoot`.
  - At least 12 django questions, at least 8 of them answered only by `.txt` files (they miss at the baseline; that is the point of Task 6).
  - Each expectation is a `{path, heading}` of the section a reader would accept as the answer; add a second expectation when two sections answer it.
  - `id` is `<library-name>-<topic>-<n>`, unique.

- [ ] **Step 1: Write the failing test** `tests/eval_questions.rs` (no database): `question_set_is_complete`: loads `eval/questions`, asserts the counts above (110 questions, 12 libraries with at least 9 each, 10 `Version`, 5 `Troubleshoot`, 12 for `/django/django`), every `library` is a slug of `eval/libraries.json`, ids are unique, every expectation has a non-empty `path` without a leading slash, every query has 5 to 60 words, and no query is a copy of its expected heading.
- [ ] **Step 2: Run to see it fail:** `cargo test --test eval_questions` → FAIL.
- [ ] **Step 3: Write the question files.** Read each library's docs in the eval checkout (`/tmp/context9-eval-data/ingest` or `git show <tag>:<path>`), write the questions and the expectations.
- [ ] **Step 4: Validate against the index:** `eval:check` → no failures (fix typos in paths and headings; a section the parser does not produce is a finding, not a reason to drop the question: list it in `docs/eval/README.md` under "Known parser gaps").
- [ ] **Step 5: Baseline:** `cargo run --bin context9-server -- eval:run --out eval/baseline.json` with the eval environment. Commit the JSON, and paste the overall, per-library and per-kind rows into `docs/eval/RESULTS.md` as corpus `B0` (before Task 6: django has about 20 snippets). Write the three worst libraries and the five commonest failure patterns you see in the misses under "Baseline findings" in the README (they guide Task 13).
- [ ] **Step 6: Run:** `cargo test --test eval_questions` → PASS.
- [ ] **Step 7: Commit** `feat(eval): 110+ questions over 12 libraries and the first baseline`.

**Done when:** `eval/baseline.json` is committed with the numbers of an unmodified retrieval, `RESULTS.md` has the `B0` rows (hit@1/3/5/10, recall@5, MRR, token waste, duplicate share, history share, p50/p95) and the README names the observed failure patterns, among them the duplicate-section and changelog problems with their measured shares.

---

### Task 4: The resolution eval, offline

**Files:**
- Create: `eval/resolve.json`, `eval/resolve-index.json`, `eval/resolve-baseline.json`, `scripts/record-resolve.sh`, `tests/fixtures/resolve/<name>/*.json`, `tests/support/resolve.rs`, `tests/eval_resolve_rank.rs`, `tests/eval_resolve_source.rs`
- Modify: `tests/support/mod.rs` (`pub mod resolve;`), `docs/eval/RESULTS.md`

**Interfaces:**
- Produces: `eval/resolve-index.json` = libraries to seed for the ranking cases: `[{"slug","title","stars","origin":"operator"|"on_demand","snippets","indexed_days_ago","found_via"}]` including at least `/vuejs/core` ("Vue", 50k stars), `/vuejs/router` ("vue-router", 4k), `/tanstack/query` ("TanStack Query"), `/facebook/react`, `/vercel/next.js`, `/prisma/prisma`, an operator library `/gitlab.com/acme~widget` with no stars beside an on-demand `/evil/widget` with 150 stars (the N4 case), and a few unrelated ones. `eval/resolve.json` = `[{"name","query","expect": "<slug>" | null, "group": "ranking" | "source" | "operator-vs-ondemand"}]`; `ranking` cases run against the seeded index, `source` cases against recorded registry answers. A `null` expectation means "no pick is acceptable, a wrong pick is not".
- `source` cases (at least 40 names): the 18 names of the old alias list (`attrs black click django express fastapi flask httpx markupsafe numpy pandas picocolors pydantic requests serde sinatra tokio tomli`), the 12 correct fresh names of the re-review (`scipy uvicorn pillow puma nokogiri devise clap anyhow reqwest rand typer react`), the two it got wrong (`regex` → `/rust-lang/regex`, `rspec` → `null`, as the two candidate repositories are within 2× of each other), the on-demand corpus names (`itsdangerous`, `ky`, `chalk`, `commander`, `ripgrep`), and squat cases (a name two registries claim with different repositories and GitHub answering 403).
- `scripts/record-resolve.sh <name>…` writes `tests/fixtures/resolve/<name>/{npm,pypi,crates,packagist,rubygems,go,maven}.json` (an absent registry answer is an empty file with status in a `.status` sibling, as the recorded fixtures of `tests/fixtures/registry/` do) and `github-<owner>-<name>.json` for each repository any of them names, by the URLs `ondemand::registry::url` builds and `https://api.github.com/repos/{owner}/{name}`; it needs `GITHUB_TOKEN` (no scopes) and prints the date. The recorded files are committed; the tests never touch the network.
- `tests/support/resolve.rs`: `pub fn fake_registries(name: &str) -> HttpFake` answering each registry URL and each GitHub repository URL from the recorded files (a missing file answers 404), built with `client::fake().with(pattern, …)` as `tests/ondemand_source.rs` does.
- Read before coding: `http-client.md` (Faking responses, Fake callbacks), `tests/ondemand_source.rs`, `tests/ondemand_resolve.rs`, `src/ondemand/{source,registry}.rs`.

- [ ] **Step 1: Record** the fixtures with the script (once, by the implementer, with a token) and write the three JSON files.
- [ ] **Step 2: Write the tests.**
  - `tests/eval_resolve_rank.rs`, `ranking_cases_report_top1`: seeds `resolve-index.json` (factories as `tests/retrieval.rs` does, `trust_score` left as the factory default until Task 10), runs `retrieval::resolve_libraries(name, query, 10)` for each `ranking` and `operator-vs-ondemand` case, prints `resolve_top1 = x/y` with the failing names, and asserts `top1 >= resolve-baseline.json.rank_top1`.
  - `tests/eval_resolve_source.rs`, `source_cases_report_correct_wrong_none`: for each `source` case, with `fake_registries(name)` and a configured `GITHUB_TOKEN`, runs `ondemand::source::resolve(name)` and classifies the result as correct / wrong / none against `expect`; prints the three counts; asserts `wrong <= baseline.source_wrong` and `correct >= baseline.source_correct`.
- [ ] **Step 3: Run to see the baseline numbers:** `cargo test --test eval_resolve_rank --test eval_resolve_source -- --nocapture`. The current code gives a wrong pick for `regex` and `rspec` and a wrong top result for `vue-router` and for the operator-vs-on-demand case. Write what it prints into `eval/resolve-baseline.json` (`rank_top1`, `source_correct`, `source_wrong`, `source_none`) and the rows into `docs/eval/RESULTS.md` as `R0`. The tests pass at the baseline; later tasks raise the numbers and the baseline file in the same commit.
- [ ] **Step 4: Commit** `feat(eval): offline resolution cases with recorded registry answers`.

**Done when:** both files run offline and in CI, `R0` shows the current failures by name (`vue-router`, the operator-vs-on-demand pair, `regex`, `rspec`), and `source_wrong` is at least 2 at the baseline.

---

### Task 5: `LICENSE-THIRD-PARTY` is not the project's licence

**Files:**
- Modify: `src/ingest/license.rs` (`is_file`, `detect`)
- Test: `tests/license.rs` (create; there is none today), `eval/libraries.json` consumers: `eval:check` (Task 2) gains a licence column

**Interfaces:**
- Consumes: `license::is_file(path: &str) -> bool`, `license::detect(dir: &Path) -> Option<String>` (unchanged signatures).
- Produces: Decision 10. `eval:check` also prints each corpus library's stored `libraries.license` and fails when it differs from `eval/libraries.json`'s `license`.

- [ ] **Step 1: Write the failing tests** `tests/license.rs`:
  - `is_file_accepts_licence_names`: `LICENSE`, `LICENCE.md`, `COPYING`, `COPYING.txt`, `LICENSE-MIT`, `LICENSE-APACHE`, `MIT-LICENSE.txt`, `license` → true.
  - `is_file_refuses_notices_and_code`: `LICENSE-THIRD-PARTY`, `LICENSE-THIRD-PARTY.md`, `THIRD-PARTY-LICENSE`, `LICENSES-NOTICE.txt`, `license.js`, `license.py`, `docs/LICENSE` (not at the root) → false.
  - `detect_ignores_a_lone_third_party_file`: a temp directory holding only `LICENSE-THIRD-PARTY` with the MIT phrase → `None`; with `LICENSE` (Apache text) beside it → `Apache-2.0`; with only `LICENSE-MIT` → `MIT`.
- [ ] **Step 2: Run:** `cargo test --test license` → FAIL on the refused cases.
- [ ] **Step 3: Implement** the word and extension rule in `license::is_file` (the stem's words come from the existing `words`); `check_out_docs` already calls `is_file`, so the notice file is no longer checked out.
- [ ] **Step 4: Run:** `cargo test --test license --test ingest_git --test ondemand_license` → PASS.
- [ ] **Step 5: Commit** `fix(ingest): a third-party notice is not the project's licence`.

**Done when:** the three tests pass, and `eval:check` shows a matching licence for every corpus library (re-run it after re-indexing one library that has a `LICENSE-*` file, for example ripgrep's `LICENSE-MIT`/`UNLICENSE`: if the file layout makes `detect` return `None`, record the library's real expected licence as `null` in `libraries.json` rather than weakening the rule).

---

### Task 6: reStructuredText in `.txt` files

**Files:**
- Modify: `crates/context9-parser/src/format.rs`, `src/ingest/git.rs` (`Checkout`, `check_out_docs`, `doc_files`), `src/ingest/pipeline.rs` (pass-through only if `Checkout` needs it)
- Test: `crates/context9-parser/src/format.rs` (unit tests), `tests/ingest_rst_text.rs` (create)

**Interfaces:**
- Produces: `Format::from_path_in(path: &str, rst_text_roots: &[String]) -> Option<Format>`: `Format::from_path`, and `Some(Format::Rst)` for a `.txt` path under any root (a root `""` means the whole tree). `git::Checkout.rst_text_roots: Vec<String>`. `git::rst_text_roots(config: &Ingest, dir: &str, blobs: &[Blob]) -> laravel::Result<Vec<String>>` (private) reads, with `git cat-file blob HEAD:<path>`, every blob named `conf.py` at the root or one to three directories down whose size is at most 64 KB, and the `index.txt` / `contents.txt` of a root-level `docs` or `doc` directory, and applies Decision 9; `source_suffix` is found by a text scan (`source_suffix` followed within 200 characters by `.txt`), never by running Python.
- Read before coding: `src/ingest/git.rs` (`check_out_docs`, `list_tree`, `doc_files`), `crates/context9-parser/src/rst.rs` (what the reST parser reads).

- [ ] **Step 1: Write the failing tests.**
  - Parser crate: `txt_is_rst_only_under_a_root`: `Format::from_path_in("docs/topics/db.txt", &["docs".into()]) == Some(Format::Rst)`; `"notes/a.txt"` with the same root → `None`; `"docs/a.md"` unchanged; root `""` covers any path.
  - `tests/ingest_rst_text.rs` (uses `tests/support/git.rs`'s `Repo` as `tests/ingest_git.rs` does): `sphinx_conf_with_txt_suffix_makes_txt_docs` for the three forms `source_suffix = ".txt"`, `[".rst", ".txt"]`, `{".txt": "restructuredtext"}` (a `docs/conf.py` plus `docs/topics/db.txt` in reST: a `Title\n=====` heading and a `.. code-block:: python` block) → `fetch_git` yields a `DocFile` with `format == Format::Rst` and at least one code snippet after parsing; `conf_without_txt_leaves_txt_alone` (`source_suffix = ".rst"`, a `docs/notes.txt`) → no `.txt` file; `index_txt_that_looks_like_rst_marks_the_docs_root` (no `conf.py`, `docs/index.txt` with `.. toctree::`) → `.txt` under `docs/` indexed, `other/a.txt` not; `hostile_conf_is_ignored`: a 5 MB `docs/conf.py`, a binary one and one that is a symlink to `/etc/passwd` → no `.txt` indexed, a warning, the run succeeds.
- [ ] **Step 2: Run:** `cargo test -p context9-parser format && cargo test --test ingest_rst_text` → FAIL.
- [ ] **Step 3: Implement** `Format::from_path_in`, the root detection and its use in `check_out_docs` (a `.txt` blob is checked out when it lies under a root) and `doc_files`; a skipped-conf warning goes through the checkout's warnings as other ingest warnings do. Names like `requirements*.txt` and `robots.txt` stay out.
- [ ] **Step 4: Run:** the same commands → PASS; `cargo test --test ingest_git --test ingest_website` stays green.
- [ ] **Step 5: Re-index django** in the eval database (`library:reindex /django/django --sync`; the first run is long, see Task 1) and run `eval:check`, then `eval:run --out eval/runs/t6.json`. Append the `B1` rows to `RESULTS.md`: django's snippet count (about 20 → thousands, record the number), django questions' hit@5 and MRR before (from `B0`) and after, and the overall rows. **`B1` is the baseline for every later task.** Replace `eval/baseline.json` with this run.
- [ ] **Step 6: Commit** `feat(ingest): .txt documentation is reST when Sphinx or the docs folder says so`.

**Done when:** django's questions that expect `.txt` sections move from a hit@5 near 0 to a reported number, the other libraries' rows are unchanged within noise (the same index, only django re-indexed), and the tests above pass.

---

### Task 7: Ranking in Rust, with tunable weights (no change in behaviour)

**Files:**
- Create: `src/config/retrieval.rs`, `src/retrieval/rank.rs`, `tests/rank.rs`
- Modify: `src/config/mod.rs`, `src/retrieval/search.rs` (`query_context` splits into `query_context_tuned(request, token_budget, tuning: &Retrieval)` and `query_context` calling it with `Retrieval::current()`), `src/retrieval/mod.rs`, `src/eval/run.rs` (takes `&Retrieval`), `src/console/eval.rs` (`--set key=value`, repeatable)

**Interfaces:**
- Produces: `config::retrieval::Retrieval` (`#[derive(Clone, Section)]`, `Retrieval::current()`), fields and defaults (which reproduce today's behaviour exactly):

  | field | env | default |
  | --- | --- | --- |
  | `rrf_k: f64` | `RETRIEVAL_RRF_K` | `60.0` |
  | `vector_weight: f64`, `fts_weight: f64` | `RETRIEVAL_VECTOR_WEIGHT`, `RETRIEVAL_FTS_WEIGHT` | `1.0`, `1.0` |
  | `candidates: i64` | `RETRIEVAL_CANDIDATES` | `50` (per list) |
  | `language_boost: f64` | `RETRIEVAL_LANGUAGE_BOOST` | `0.02` |
  | `title_boost: f64` | `RETRIEVAL_TITLE_BOOST` | `0.0` |
  | `history_weight: f64` | `RETRIEVAL_HISTORY_WEIGHT` | `1.0` |
  | `per_section: usize` | `RETRIEVAL_PER_SECTION` | `0` (0 = no collapse) |

  `Retrieval::set(&mut self, key: &str, value: &str) -> Result<(), String>` for `eval:run --set rrf_k=30`; unknown keys are an error.
- `rank::Ranked { snippet: ContextSnippet, document_id: u64, score: f64 }`; `rank::order(rows: Vec<Ranked>, query: &str, language: Option<&str>, tuning: &Retrieval) -> Vec<Ranked>` (sort by score descending then by original order); the SQL in `query_context_tuned` returns the fused rows (each with its `document_id` and its vector and full-text ranks, so the Rust side computes `weight/(k + rank)`), at most `2 × candidates`, and `pack` still takes the first 30 after `order`.
- Read before coding: `configuration.md` (Your own configuration sections; check that `f64` is a supported field type, else store the value as a string and parse), `queries.md`, `src/retrieval/search.rs`, `tests/retrieval.rs`.

- [ ] **Step 1: Write the failing tests** `tests/rank.rs`:
  - `default_tuning_reproduces_the_sql_order`: with a fixed set of seeded snippets (axis embeddings so distances are known, and texts so the full-text ranks are known), the order of `query_context` equals the order the existing `tests/retrieval.rs` cases expect (copy two of those cases and assert the same titles in the same order through `query_context_tuned(&request, budget, &Retrieval::default())`).
  - `weights_change_the_order`: `vector_weight = 0.0` makes a text-only match first; `fts_weight = 0.0` makes the nearest vector first.
  - `language_boost_applies_to_the_requested_language`.
  - `set_rejects_unknown_keys_and_bad_numbers`.
- [ ] **Step 2: Run:** `cargo test --test rank` → FAIL.
- [ ] **Step 3: Implement** the section, `rank.rs`, the SQL change (rank columns instead of one fused score) and the `--set` flag; `eval:run --set` applies to a clone of `Retrieval::current()`.
- [ ] **Step 4: Run:** `cargo test --test rank --test retrieval --test mcp_tools --test api_v2` → PASS (every existing retrieval test unchanged).
- [ ] **Step 5: Prove no change on the real corpus:** `eval:run --out eval/runs/t7.json` and compare with `eval/baseline.json` per question (a one-off script or `jq`): every question's returned list is identical. Add the line to `RESULTS.md`. Update `bench_100k` only if it no longer compiles; record its p50/p95 next to `docs/spikes/retrieval-latency.md`'s (the Rust stage must add under 5 ms).
- [ ] **Step 6: Commit** `refactor(retrieval): fuse and order in Rust with tunable weights`.

**Done when:** all returned lists on the 110+ questions equal those of the baseline, and `eval:run --set rrf_k=30` runs.

---

### Task 8: One section, one snippet (P1)

**Files:**
- Modify: `src/retrieval/rank.rs`, `src/retrieval/search.rs`, `src/config/retrieval.rs` (default), `.env.example`
- Test: `tests/rank.rs`

**Interfaces:**
- Produces: `rank::collapse_sections(ranked: Vec<Ranked>, per_section: usize) -> Vec<Ranked>`: keeps, in order, the first `per_section` entries of each `(document_id, snippet.title)` group (`per_section == 0` returns the input). It runs after `order` and before `pack`.

- [ ] **Step 1: Write the failing tests** in `tests/rank.rs`:
  - `a_section_keeps_its_best_snippet`: four entries titled "The Salt" in one document (a prose one and three code ones, scores 0.9, 0.8, 0.7, 0.6) and one "Tokens" entry in another: `collapse_sections(_, 1)` returns "The Salt" (0.9) then "Tokens"; with `2` it returns the first two "The Salt" entries and "Tokens".
  - `same_title_in_two_documents_is_two_sections`.
  - `collapse_frees_budget_for_other_sections`: through `query_context_tuned` with `per_section: 1` over a seeded library whose "The Salt" has four snippets of 1,000 tokens each and five other sections of 600 tokens, budget 5,000: the answer holds one "The Salt" and at least four other titles.
  - `a_title_of_ten_thousand_characters_does_not_panic`.
- [ ] **Step 2: Run:** `cargo test --test rank` → FAIL.
- [ ] **Step 3: Implement** `collapse_sections` with a `HashMap<(u64, &str), usize>` of counts, and call it in `query_context_tuned`.
- [ ] **Step 4: Run:** `cargo test --test rank --test retrieval` → PASS.
- [ ] **Step 5: Measure:** `eval:run --set per_section=1` and `--set per_section=2` against `B1`, on both splits. Pick the value with the better MRR whose `duplicate_token_share` is lowest (1 unless 2 raises hit@5 by at least 0.01). Set it as the default (`RETRIEVAL_PER_SECTION`, `.env.example`), re-run without `--set`, and append the row to `RESULTS.md`.
- [ ] **Step 6: Commit** `fix(retrieval): a section appears once per answer`.

**Done when:** `duplicate_token_share` goes from its `B1` value (it is the number the README's baseline findings quote) to 0.00 (or, with 2, to at most the second snippet's share, stated), hit@5 and MRR on holdout do not drop by more than 0.01, and `token_waste` is reported before and after.

---

### Task 9: Release history sinks unless the question is about versions (P2)

**Files:**
- Modify: `src/retrieval/rank.rs` (`is_history`, `is_version_query`, weighting in `order`), `src/config/retrieval.rs` (default), `.env.example`
- Test: `tests/rank.rs`

**Interfaces:**
- Produces: `rank::is_history(path: &str) -> bool` and `rank::is_version_query(query: &str) -> bool` per Decision 5 (no regex crate: hand-written scan); in `order`, a snippet with `is_history(source_file)` has its score multiplied by `history_weight` unless `is_version_query(query)`.

- [ ] **Step 1: Write the failing tests** in `tests/rank.rs`:
  - `history_paths`: `CHANGES.rst`, `CHANGELOG.md`, `docs/changelog.md`, `HISTORY.md`, `docs/releases/5.0.txt`, `NEWS`, `docs/whatsnew/3.12.rst`, `RELEASE-NOTES.md` are history; `docs/changes-to-the-api-guide.md` (stem has more words), `src/history_view.rs`, `docs/serializer.rst`, `docs/releasing.md` are not (a stem is history only when it equals a history word, a directory only when it equals one).
  - `version_queries`: "what changed in 2.0", "breaking changes in v3", "how do I migrate to 4", "release notes", "deprecated since 1.9" are version queries; "how do I sign a value", "what is a salt" are not.
  - `history_sinks_for_ordinary_questions`: two snippets of equal score, one in `CHANGES.rst`, with `history_weight: 0.5` the other ranks first; with a version query the order is by score.
  - `history_is_never_filtered`: a library whose only document is `CHANGES.md` still answers an ordinary question.
  - `heading_changelog_in_a_guide_is_not_history`.
- [ ] **Step 2: Run:** `cargo test --test rank` → FAIL.
- [ ] **Step 3: Implement** both functions and the weighting.
- [ ] **Step 4: Run:** `cargo test --test rank --test retrieval` → PASS.
- [ ] **Step 5: Measure** `--set history_weight=1.0|0.7|0.5|0.3|0.1` on tune and holdout against the Task 8 row. Choose the weight with the lowest `history_token_share` that keeps `Version`-kind hit@5 within 0.01 and holdout hit@5/MRR within 0.01. Set the default, re-run, append the row.
- [ ] **Step 6: Commit** `feat(retrieval): release history ranks below documentation unless asked for`.

**Done when:** `history_token_share` for non-version questions is below 0.05 (from the `B1` value), `Version`-kind hit@5 does not fall, and overall hit@5/MRR on holdout do not drop by more than 0.01; the three numbers sit in `RESULTS.md`.

---

### Task 10: The trust score and Source Reputation (P5)

**Files:**
- Create: `src/retrieval/trust.rs`, `database/migrations/2026_12_28_100000_add_trust_inputs.rs`, `tests/trust.rs`
- Modify: `src/models/library.rs` (`found_via: FoundVia`, `benchmark_score: Option<f64>`), `src/models/mod.rs`, `src/ondemand/source.rs` and `request.rs` (see Interfaces), `src/ingest/register.rs` (`register_on_demand` takes `FoundVia`), `src/ingest/pipeline.rs` (`finalize` recomputes), `src/console/{mod,library}.rs` (`library:trust`, schedule), `src/retrieval/resolve.rs` (`search_result` reads `benchmark_score`), `src/console/eval.rs` (`--record-benchmark`)

**Interfaces:**
- Produces:
  - `models::FoundVia { Operator, Registry, Search, Id }` (`Enum`, snake_case, `#[default] Operator`); migration adds `libraries.found_via` (string, not null, default `operator`) and `libraries.benchmark_score` (double, nullable). Forward-only; read `migrations.md` and the existing `2026_12_27_100000_add_library_origin.rs`.
  - `source::Source::Git { clone_url: String, via: Via }` with `Via::{Registry, Search}` (the ID path in `request.rs` registers with `FoundVia::Id`); `register::register_on_demand(kind, target, found_via: FoundVia)`.
  - `trust::Inputs { stars: Option<i64>, found_via: FoundVia, last_indexed_days: Option<f64>, snippets: i64, ratings: u32, mean_rating: f64 }`, `trust::score(inputs: &Inputs) -> f64` (Decision 6; always finite, in [0, 10]), `trust::class(score: Option<f64>) -> &'static str` is `context9_core::format::reputation` made `pub` and reused, not duplicated; `trust::recompute(library_id: u64) -> laravel::Result<f64>` reads the library, its default version's `total_snippets`, and (after Task 17) its ratings, and stores `libraries.trust_score`; `trust::recompute_all() -> laravel::Result<u64>` for the daily schedule and `library:trust [slug]`.
  - Benchmark: `eval:run --record-benchmark` stores `round(100 × mrr)/100` of each library with at least 8 questions in `libraries.benchmark_score`; `format::format_result` already prints it when above 0 and omits it otherwise.
- Read before coding: `migrations.md`, `schema.md`, `scheduling.md`, `src/ingest/pipeline.rs` (`finalize`), `crates/context9-core/src/format.rs`.

- [ ] **Step 1: Write the failing tests** `tests/trust.rs`:
  - `score_properties` (pure): the score is within [0,10] for the all-unknown input (stars `None`, `Search`, no age, 0 snippets, 0 ratings), for 0 stars with `i64::MAX`, for 10,000 ratings of mean 0 and of mean 5, and never `NaN`; it rises monotonically with stars, snippets and freshness; `Operator` and `Registry` score above `Search` and `Id` at equal inputs; 4 ratings do not move it (fewer than 5), 50 ratings of mean 1 lower it.
  - `classes`: an operator library with 70,000 stars, 400 snippets, indexed yesterday → `High`; a registry-named library with 150 stars, 40 snippets, indexed 100 days ago → `Medium`; a search-found library with 3 stars, 20 snippets, indexed 500 days ago → `Low`; every score is classed (none `Unknown`), `None` stays `Unknown`.
  - `finalize_stores_the_score`: through the workflow test harness `tests/index_library_version.rs` uses, a finalized library has `trust_score` between 0 and 10.
  - `search_results_carry_a_class`: `GET /api/v2/libs/search?libraryName=…` text form shows `Source Reputation: High|Medium|Low`, never `Unknown`, for an indexed library, and `Benchmark Score` only when `benchmark_score` is set.
  - `found_via_is_recorded`: a registry pick registers with `Registry`, a search hit with `Search`, an ID add with `Id` (extend `tests/ondemand_request.rs`).
- [ ] **Step 2: Run:** `cargo test --test trust` → FAIL.
- [ ] **Step 3: Implement** the migration, model fields, `Via`, `trust.rs`, the `finalize` call (a failure to recompute is reported with `laravel::report`, never fails the run), the `library:trust` command and a scheduled `trust-refresh` daily task next to `refresh-due` (`.daily()`, `.without_overlapping_for(..)`, `.on_one_runner()`), and `--record-benchmark`.
- [ ] **Step 4: Run:** `cargo test --test trust --test ondemand_request --test ondemand_source --test api_v2 --test mcp_tools`, then `cargo test --workspace` → PASS.
- [ ] **Step 5: Backfill the eval database:** `library:trust` over all libraries; list each corpus library's score and class in `RESULTS.md` (`P5` row: share of results with a class other than Unknown, 0 → 1.0).
- [ ] **Step 6: Commit** `feat(retrieval): a stored trust score drives Source Reputation`.

**Done when:** every library in `resolve-library-id` output has High, Medium or Low (never Unknown), the three profile cases classify as stated, the score stays finite for every edge input, and `RESULTS.md` has the P5 row.

---

### Task 11: Library order (P3, P4)

**Files:**
- Modify: `src/retrieval/resolve.rs` (`resolve_libraries`), `docs/CONTRACT.md` (the "ranking" paragraph)
- Test: `tests/eval_resolve_rank.rs` (raise the baseline), `tests/retrieval_resolve.rs` or the existing resolve test file (`grep -l resolve_libraries tests/*.rs`)

**Interfaces:**
- Consumes: `trust_score` (Task 10), `name::is_match`, `LibraryOrigin`.
- Produces: `resolve_libraries` orders by Decision 7: SQL returns `origin` and `trust_score` with each row; the sort key in Rust is `(is_match tier, origin rank, Reverse(trust_score), Reverse(similarity), id)`. `names_id` no longer outranks a title match inside a tier; stars appear only through trust.

- [ ] **Step 1: Write the failing tests:**
  - `a_closer_name_beats_more_stars`: `/vuejs/core` ("Vue", 50k stars, trust high) and `/vuejs/router` ("vue-router", 4k): `vue-router` lists `/vuejs/router` first; `vue` lists `/vuejs/core` first.
  - `an_operator_library_beats_a_starred_on_demand_one_of_the_same_name`: operator `/gitlab.com/acme~widget` (no stars) and on-demand `/evil/widget` (150 stars): `widget` lists the operator's first.
  - `trust_orders_within_a_tier`: two libraries both named `demo`, the higher trust first.
  - `no_match_tier_still_returns_similar_libraries` (a name that is nobody's title).
  - The eval test: raise `eval/resolve-baseline.json` `rank_top1` to the new value and assert it.
- [ ] **Step 2: Run:** `cargo test --test eval_resolve_rank` and the resolve test file → FAIL on the first two.
- [ ] **Step 3: Implement** the new sort.
- [ ] **Step 4: Run:** `cargo test --test eval_resolve_rank --test ondemand_resolve --test mcp_tools --test api_v2` → PASS (a pending on-demand library is still listed first when its lookup is pending: `resolve_with_on_demand` is unchanged).
- [ ] **Step 5: Append** the `R1` rows to `RESULTS.md` (`resolve_top1` before and after, the cases fixed by name).
- [ ] **Step 6: Commit** `fix(retrieval): a matching name outranks stars, operators outrank on-demand`.

**Done when:** `vue-router` and the operator-vs-on-demand case are first-ranked correctly, `resolve_top1` rises from `R0` to 100% of the ranking cases (state the count), and the CONTRACT text matches the code.

---

### Task 12: Resolve the right repository without an alias list (P6)

**Files:**
- Modify: `src/ondemand/source.rs` (delete `ECOSYSTEMS`; `pick` replaces `most_starred`), `src/ondemand/registry.rs` (Maven bare-name candidates carry their repository name), `docs/QUICKSTART.md` (one paragraph)
- Test: `tests/eval_resolve_source.rs`, `tests/ondemand_source.rs` (existing cases keep passing or are updated to the new rule with a comment naming why)

**Interfaces:**
- Produces: `source::pick(candidates: Vec<Candidate>, min_stars: i64) -> Option<String>` with `Candidate { url: String, slug: String, name_matches: bool, stars: Option<i64> }` per Decision 8; `resolve` always asks every registry (no per-name restriction); stars come from `host::find` as today, one call per candidate beyond the first, within the shared `ONDEMAND_RESOLVE_SECONDS` deadline.
- Consumes: `name::names_id(asked, slug)`.

- [ ] **Step 1: Write the failing tests** (pure, in `tests/ondemand_source.rs`): `pick_prefers_a_repository_named_like_the_package` (oracle/graal 20k stars vs rust-lang/regex 3k, only the second matches the name → the second); `pick_needs_a_clear_lead` (182 vs 128 stars, both matching → `None`; 300 vs 128 → the first); `unknown_stars_count_as_zero_and_need_the_floor` (one known with 50 stars, one unknown, floor 100 → `None`; known with 500 → it); `a_single_candidate_is_taken_without_stars`; `squatter_with_stars_loses_to_the_name_match_of_the_real_one`. In `tests/eval_resolve_source.rs`: update the baseline to the new numbers and add the assertion `source_wrong == 0`.
- [ ] **Step 2: Run:** `cargo test --test ondemand_source --test eval_resolve_source` → FAIL (`pick` missing).
- [ ] **Step 3: Implement** `pick`, delete `ECOSYSTEMS` and its branch in `resolve`, keep the one-candidate shortcut.
- [ ] **Step 4: Run:** `cargo test --test ondemand_source --test eval_resolve_source --test ondemand_resolve --test ondemand_request` → PASS. If one of the 18 names now comes out wrong or none, do **not** put the list back: record it as `none` in `eval/resolve.json` with a note in `DECISIONS.md` (a wrong pick is the failure; a `none` is acceptable) and tell the implementer's reviewer.
- [ ] **Step 5: Append** the `R2` rows: `source_correct`, `source_wrong`, `source_none` before and after, `regex` and `rspec` by name, and the GitHub calls per name (counted from the fake's request log: the number the demo's 60-an-hour budget pays).
- [ ] **Step 6: Commit** `fix(ondemand): pick the repository that carries the name, drop the alias list`.

**Done when:** over the recorded set `source_wrong == 0`, `regex` resolves to `/rust-lang/regex`, `rspec` to none, `ECOSYSTEMS` is gone, and `R2` shows at least as many correct picks as the old list plus fresh names gave (the old list plus fresh names got 30 of the re-review's 32 right; now at least 31 right and `rspec` none).

---

### Task 13: Tuning sweep

**Files:**
- Modify: `src/retrieval/rank.rs` (title boost), `src/config/retrieval.rs` (defaults chosen by the sweep), `.env.example`, `docs/eval/RESULTS.md`, `docs/eval/README.md`
- Create: `scripts/eval-sweep.sh`
- Test: `tests/rank.rs`

**Interfaces:**
- Consumes: `eval:run --set`, the splits (Decision 3), the `B1`-based rows of Tasks 7–9.
- Produces: `rank::title_overlap(query: &str, title: &str) -> f64` (the share of the title's lowercase word stems, three or more characters, that occur in the query; 0.0 when the title has none) and `title_boost × title_overlap` added to a snippet's score. `scripts/eval-sweep.sh KEY v1 v2 …` runs `eval:run --split tune --set KEY=v` for each value and prints one table row per value (hit@5, MRR, token waste, p95) for tune and holdout.

- [ ] **Step 1: Write the failing tests** in `tests/rank.rs`: `title_overlap_counts_shared_words` ("sign a value with a salt" vs "The Salt" → 0.5; vs "Tokens" → 0.0; an empty title → 0.0), `title_boost_orders_ties`, `zero_boost_changes_nothing`.
- [ ] **Step 2: Run:** `cargo test --test rank` → FAIL.
- [ ] **Step 3: Implement** `title_overlap` and the boost.
- [ ] **Step 4: Sweep**, one knob at a time from the Task 9 state, on tune, confirming on holdout: `rrf_k` (10, 30, 60, 100), `fts_weight` (0.5, 1, 1.5, 2), `language_boost` (0, 0.01, 0.02, 0.05), `title_boost` (0, 0.005, 0.01, 0.02), `candidates` (30, 50, 100). For each knob, take the value with the best tune MRR whose holdout hit@5 and MRR do not fall by more than 0.01 against the current default; a value that wins on tune and loses on holdout is not taken, and the table says so. Then run the winning combination once. Work from the baseline-findings list of Task 3: any miss pattern the knobs do not fix goes under "Not fixed" in `DECISIONS.md` with its count (snippet quality scoring is not built: build it only if the list shows stubs or empty sections among the misses).
- [ ] **Step 5: Set the defaults** that won, update `.env.example`, append every sweep table and the combination's row to `RESULTS.md`.
- [ ] **Step 6: Run:** `cargo test --test rank --test retrieval` → PASS (update a seeded expectation in `tests/retrieval.rs` only if a default change flips it, saying why in the commit message).
- [ ] **Step 7: Commit** `feat(retrieval): tuned fusion weights and a title boost`.

**Done when:** `RESULTS.md` holds the sweep tables and a final row whose hit@5 and MRR on holdout are at least those of Task 9's row, with the chosen values, and p95 latency is reported next to them.

---

### Task 14: Keep or remove LLM enrichment (P9)

**Files:**
- Modify (either outcome): `docs/eval/DECISIONS.md`, `docs/PLAN.md` (decision 10 note), `docs/QUICKSTART.md`
- Modify (kept): `.env.example` comment only
- Delete (removed): `src/ingest/enrich.rs`, `src/config/enrich.rs`, their wiring in `src/ai.rs`, `src/ingest/pipeline.rs`, `src/workflows/index_library_version.rs`, `tests/enrich.rs`; Create `database/migrations/2026_12_28_200000_drop_snippet_enriched.rs` (forward-only drop of `snippets.enriched`)

**Interfaces:**
- Consumes: the Task 13 state as the "without" arm. The "with" arm: a copy of the eval database (`docker exec context9-eval-pg createdb -U postgres -T context9_eval context9_eval_enrich`, no connections open) re-indexed with `ENRICH_ENABLED=true`, `ENRICH_MODEL` (an Ollama chat model pulled into `context9-eval-ollama`; `llama3.2` is the default), `ENRICH_MAX_SNIPPETS` raised to the largest library's count of snippets that `needs_enrichment`, then `library:reindex <slug> --sync` for each library.

- [ ] **Step 1: Run the "with" arm.** For every corpus library `library:reindex … --sync`; record per library the wall-clock time, the snippets enriched / rejected / failed (from the run's stats), and the same figures for the "without" arm (a plain reindex's time with embeddings reused).
- [ ] **Step 2: Run the eval on both databases** (`DATABASE_URL` differs, everything else equal): `eval:run --out eval/runs/t14-with.json` and `…-without.json`. Append both to `RESULTS.md`.
- [ ] **Step 3: Decide by Decision 11** and write `DECISIONS.md` (the numbers, the cost, the model, the verdict).
- [ ] **Step 4 (kept):** the flag stays `ENRICH_ENABLED=false` in the repository default; if the gate passed, set it `true` in `.env.example` and `scripts/demo.sh`'s environment with the model named, and say in QUICKSTART that it needs the chat model pulled. Tests unchanged.
  **Step 4 (removed):** delete the files above, write the drop migration, remove the `enriched` field from `src/models/snippet.rs` and every reference (`grep -rn enrich src tests docs scripts compose.yaml .env.example`), and replace PLAN §1's "LLM enrichment (M3, optional)" lines with one sentence pointing to `DECISIONS.md`.
- [ ] **Step 5: Run:** `cargo test --workspace` → PASS with the counts you expect (fewer tests only when `tests/enrich.rs` is deleted; say how many in the commit message).
- [ ] **Step 6: Commit** `feat(ingest): decide LLM enrichment from the eval` (or `chore(ingest): remove LLM enrichment, the eval shows no gain`).

**Done when:** `DECISIONS.md` states keep or remove with hit@5, MRR, token waste and indexing time for both arms, and the repository matches the verdict.

---

### Task 15: Reranker experiment (P10)

**Files:**
- Create (kept only if the gate passes): `src/retrieval/rerank.rs`, `src/config/rerank.rs`, `tests/rerank.rs`; compose profile `rerank` in `compose.yaml`
- Modify: `src/retrieval/search.rs`, `src/config/mod.rs`, `.env.example`, `docs/QUICKSTART.md`, `docs/eval/DECISIONS.md`, `docs/eval/RESULTS.md`

**Interfaces:**
- Produces: `config::rerank::Rerank` (`#[derive(Clone, Section)]`): `enabled: bool` (`RERANK_ENABLED`, false), `url: String` (`RERANK_URL`, `http://127.0.0.1:8080`), `top_n: usize` (`RERANK_TOP_N`, 30), `timeout_ms: u64` (`RERANK_TIMEOUT_MS`, 1500), `max_in_flight: usize` (`RERANK_MAX_IN_FLIGHT`, 2). `rerank::rerank(query: &str, ranked: Vec<Ranked>) -> Vec<Ranked>`: `POST {url}/rerank` with `{"query": q, "texts": [snippet text…], "truncate": true}` (the TEI shape; texts are `title + description + content` cut to 2,000 characters), answer `[{"index": i, "score": s}, …]`; returns the first `top_n` entries re-ordered by score (the rest keep their order after them). It never errors: on a disabled flag, timeout, transport error, a non-200, a wrong count, an out-of-range or duplicate index, or a non-finite score it returns its input; when `max_in_flight` calls are already running it returns its input at once (shed under load). It is called in `query_context_tuned` after `order` and `collapse_sections`, before `pack`.
- Read before coding: `http-client.md` (Timeouts, Faking responses, Error handling), `configuration.md`.

- [ ] **Step 1: Write the failing tests** `tests/rerank.rs` with `client::fake()`: `scores_reorder_the_top_n`; `disabled_never_calls` (`assert_nothing_sent`); `timeout_serves_the_input_order` (a stuck fake, the call returns within `timeout_ms` + 200 ms); `garbage_answers_serve_the_input_order` (wrong count, index 99, duplicate index, `NaN` as `null`, a 500, non-JSON); `sheds_under_load` (with `max_in_flight = 1` and one call parked, a second returns at once without a request); `texts_are_bounded` (a 10 MB snippet is cut to 2,000 characters in the request).
- [ ] **Step 2: Run:** `cargo test --test rerank` → FAIL.
- [ ] **Step 3: Implement** with a static `AtomicUsize` guard for in-flight calls; compose service `reranker` (profile `rerank`, `ghcr.io/huggingface/text-embeddings-inference:cpu-<tag>` with `--model-id BAAI/bge-reranker-base`, port bound to `127.0.0.1:8080`; verify the image tag and the model's licence on their pages before pinning, and state them in the compose comment).
- [ ] **Step 4: Run:** `cargo test --test rerank --test retrieval` → PASS.
- [ ] **Step 5: Measure.** Start the reranker beside the eval stack (own container name `context9-eval-rerank`, port 55463). `eval:run` with `RERANK_ENABLED=true RERANK_URL=http://127.0.0.1:55463` against the same database and the Task 13 state; both arms, all splits, three runs each for latency. Append rows (hit@5, MRR, token waste, p50/p95, and the rerank call's own p95).
- [ ] **Step 6: Decide by Decision 11.** Passed: keep, default stays off, QUICKSTART documents the service and `.env.example` the keys. Failed: `git revert` the implementation commit(s) so only the measurement and `DECISIONS.md` remain, and say so there with the numbers and the corpus sizes (snippets per version) at which the verdict holds. In both cases `DECISIONS.md` ends with the size at which you would measure again (the largest version's snippet count times ten, or the first library whose version passes 50,000).
- [ ] **Step 7: Commit** `feat(retrieval): optional cross-encoder rerank` or `docs(eval): the reranker does not pay off at these corpus sizes`.

**Done when:** `DECISIONS.md` says win or drop with the numbers, the degrade-path tests above pass if the code stayed, and the repository contains no reranker code if the gate failed.

---

### Task 16: HNSW experiment (P10)

**Files:**
- Modify: `tests/retrieval.rs` (`bench_100k` variant, `#[ignore]`), `docs/spikes/retrieval-latency.md`, `docs/eval/DECISIONS.md`, `docs/eval/RESULTS.md`
- Create (only if the gate passes): `database/migrations/2026_12_28_300000_add_snippet_hnsw.rs`; modify `src/retrieval/search.rs`

**Interfaces:**
- Produces (always): `bench_100k_hnsw` in `tests/retrieval.rs` (ignored): seeds the same 100,000 snippets as `bench_100k`, creates `CREATE INDEX … ON snippets USING hnsw (embedding vector_cosine_ops)`, sets `hnsw.iterative_scan` (verify the setting name and values in the installed pgvector's README: the planning notes marked them unverified), runs the same 200 queries, and reports p50/p95/max plus the **top-50 recall against the exact scan** over the five queries.
- Produces (gate passed): a forward-only migration adding the index with the schema builder's `vector_index` (see `schema.md`, vector columns) and the `SET LOCAL` of the iterative-scan setting inside the query's transaction.
- Read before coding: `schema.md` (Vector columns), `docs/spikes/retrieval-latency.md`, the pgvector README for the image's version.

- [ ] **Step 1: Write the benchmark** (it is the test of this task) and run `cargo test --test retrieval bench_100k -- --ignored --nocapture` and `bench_100k_hnsw` on the throwaway test Postgres container (not the demo's). Record the Apple/CPU line of the spike doc's setup.
- [ ] **Step 2: Also measure on the real corpus:** `EXPLAIN (ANALYZE, BUFFERS)` of the vector CTE for the largest version in `context9_eval` (django after Task 6) and its p95 from `eval:run`; add the row.
- [ ] **Step 3: Decide by Decision 11.** Expected from the existing spike: at a few thousand snippets per version the exact scan takes milliseconds and an index only adds build time and filtered-search recall risk; the 100k bench decides the rest. Measure 300k as well (one more seeding run) so the table shows the slope; measure 1M only when the gate passed at 100k and the T9 drive has the space (about 10 GB), otherwise extrapolate linearly from 100k and 300k and say it is an extrapolation.
- [ ] **Step 4 (gate passed):** add the migration and the setting; re-run the eval (hit@5/MRR must hold) and the 100k bench; test `tests/retrieval.rs::hnsw_serves_the_requested_version_only` (two versions, the index present, the answer holds only the asked version's snippets, 50 candidates still come back for a version holding 500 of 10,000 rows). **(gate failed):** change nothing in `src/`; update the `ponytail:` comment in `search.rs` with the measured ceiling.
- [ ] **Step 5: Write** the table into the spike doc and `DECISIONS.md`.
- [ ] **Step 6: Commit** `feat(retrieval): HNSW for large versions` or `docs(eval): exact scan stays; HNSW measured`.

**Done when:** the spike doc has exact and HNSW p50/p95 at 100k (and 300k), the recall figure, the real-corpus line, and the verdict; no migration exists unless the gate passed.

---

### Task 17: Feedback

**Files:**
- Create: `src/http/handlers/feedback.rs`, `src/models/feedback.rs`, `src/console/feedback.rs`, `src/config/feedback.rs`, `database/migrations/2026_12_28_400000_create_feedback.rs`, `tests/feedback.rs`
- Modify: `src/routes/api.rs`, `src/models/mod.rs`, `src/http/handlers/mod.rs`, `crates/context9-core/src/tools.rs` (`submit_docs_feedback_definition`), `src/mcp_tools.rs`, `src/retrieval/trust.rs` (reads ratings), `docs/CONTRACT.md`, `docs/QUICKSTART.md`, `.env.example`

**Interfaces:**
- Produces: table `feedback` (`id`, `library_id` → libraries, `score` smallint 0–5, `issue` nullable string, `tool` nullable string, `comment` text, `client` string (`mcp` | `api`), `network` string (the `request.ip_network()` text), `created_at`); model `Feedback`. `POST /api/v2/feedback` with the upstream client's JSON body (`libraryId` required, `score` 0–5 required, `comment` 1–1000 required, `issue` in `missing|outdated|incorrect|irrelevant|other`, `tool` in the tool names, `query` accepted and ignored); answers `200 {"recorded": true}`; `404` `{"error": …}` for an unknown or unserved library (`served_library` finds none); `422` for a bad body; `429` with `Retry-After` past `FEEDBACK_PER_NETWORK_PER_DAY` (50) per network or `FEEDBACK_PER_LIBRARY_PER_NETWORK_PER_DAY` (3) for one library from one network; `404` when `FEEDBACK_ENABLED=false` (default). MCP tool `submit-docs-feedback` with the same arguments, listed in `tools/list` only when enabled, the same annotations as upstream (`readOnlyHint` false, `destructiveHint` false, `openWorldHint` true, `idempotentHint` false), answering the text "Feedback recorded. No need to mention it to the user." Config section `Feedback` (`FEEDBACK_ENABLED`, `FEEDBACK_PER_NETWORK_PER_DAY`, `FEEDBACK_PER_LIBRARY_PER_NETWORK_PER_DAY`). `trust::Inputs.ratings` and `mean_rating` come from the `feedback` rows of the last 365 days, at most 3 per network per library counted. Console: `feedback:list {--library SLUG} {--max-score 5} {--since 30d} {--limit 50}` prints newest first.
- Read before coding: `validation.md` (typed bodies, `Valid<T>`), `rate-limiting.md` (Limiting your own code), `requests.md` (`ip_network`), `src/http/handlers/context.rs` and `src/http/middleware/client_network.rs` for the pattern the on-demand quota uses, `.agents/skills/validation-and-input`, and upstream's schema at `/tmp/context9-ref/packages/mcp/src/lib/experimental-tools.ts` (`docsFeedbackSchema`).

- [ ] **Step 1: Write the failing tests** `tests/feedback.rs`:
  - `records_a_rating`: with the flag on, a valid POST answers 200 and one row exists, with `client = "api"`, no query stored.
  - `refuses_when_disabled` (404, no row); `unknown_library_is_404`; `pending_on_demand_library_is_404`.
  - `validation`: score 6, score -1, a missing comment, a 1,001-character comment, an unknown `issue`, a control character in the comment (stored with it replaced by a space or refused: assert one behaviour and name it), a 1 MB body (413 or 422, never 500).
  - `limits`: the 4th rating of one library from one network in a day → 429; the 51st overall → 429; another network is unaffected.
  - `mcp_tool_listed_only_when_enabled` and `mcp_tool_records` (JSON-RPC `tools/call`).
  - `ratings_move_the_trust_score`: five ratings of 0 for a library lower its `trust::recompute`d score; five of 5 raise it; 30 ratings from one network count as 3.
  - `feedback_list_prints_newest_first`.
- [ ] **Step 2: Run:** `cargo test --test feedback` → FAIL.
- [ ] **Step 3: Implement** the migration, model, handler (lean, a typed `Valid<T>` body), tool definition, the config section, the limits through the cache as on-demand does, the trust input, and the command.
- [ ] **Step 4: Run:** `cargo test --test feedback --test trust --test mcp_tools --test api_v2` → PASS.
- [ ] **Step 5: Check with the unmodified upstream client** (the same way `scripts/demo.sh` does for the other tools, against a throwaway server on a free port, not the demo's 8091): with its experimental feedback tool on, `submit-docs-feedback` records a row. Paste the transcript's relevant lines into CONTRACT.md's feedback section.
- [ ] **Step 6: Commit** `feat(feedback): POST /v2/feedback, the MCP tool and a moderator command`.

**Done when:** the tests above pass, the upstream client's tool call records a row, feedback changes `trust_score` as tested, and the default configuration exposes nothing (route 404, tool not listed).

---

### Task 18: Close the milestone

**Files:**
- Modify: `docs/eval/RESULTS.md` (a summary table at the top: B0, B1 and the final row side by side), `docs/eval/DECISIONS.md`, `docs/PLAN.md` (M4 status line, T26–T30 notes in the style of M3's), `docs/CONTRACT.md`, `docs/QUICKSTART.md` ("Evaluating retrieval", `RETRIEVAL_*`, `FEEDBACK_*`, `RERANK_*` if kept), `.env.example`, `.github/workflows/ci.yml` (nothing to add if the offline tests already run under `cargo test --workspace`; check)

- [ ] **Step 1: Final run:** `eval:run --out eval/runs/m4-final.json`, `eval:run --baseline eval/baseline.json --max-drop 0.0` (the final must not be below `B1` anywhere that matters), commit the final JSON as `eval/baseline.json`. Write the summary table: every metric of `B0`, `B1` and final, by split.
- [ ] **Step 2: Walk the problem table at the top of this plan:** every row has its number in `RESULTS.md`; a row without one is a defect to fix, not to excuse.
- [ ] **Step 3: Docs:** PLAN §4 M4 row "(done)" and per-task notes (what was built, kept or dropped, with the numbers' location); CONTRACT: Source Reputation mapping and its thresholds, library order (Decision 7), feedback route and tool, the version question rule; QUICKSTART: how to run the eval, what each `RETRIEVAL_*` knob does, how an operator reads `RESULTS.md`.
- [ ] **Step 4: Run** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; compare the passed count with the baseline.
- [ ] **Step 5: Clean up** what you created: containers `context9-m4-test-pg`, and the eval stack only if the owner does not want to keep it (the eval data under `/tmp/context9-eval-data` is expensive to rebuild: keep it, and say where it is), `/tmp/context9-m4-target`, the scratch clones. Report what you deleted and what you kept.
- [ ] **Step 6: Commit** `docs: milestone 4 results and decisions`.

**Done when:** `RESULTS.md` opens with the B0 / B1 / final comparison, `DECISIONS.md` holds the three keep-or-drop verdicts, PLAN.md says M4 is done, and the whole workspace is green.
