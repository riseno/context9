# context9 M6 (Public launch) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** context9 ends this milestone *launch-ready*: a committed 300-library seed list with a resumable seeding command rehearsed locally, better answers (heading fallback, one block per section, a token-capped default, docs-site supplements, versioned doc folders) each shown by eval numbers that do not drop, a scripted release workflow with a checklist a small model can run, everything needed to open the repository (licence, README, policies, templates, scans, a scrubbed tree), and the M5 loose ends closed. **Nothing is published, pushed, seeded in production, or made public**; each of those is the owner's step, listed in Task 27.

**Architecture:** Extend what exists; add no service. The seed list is a data file validated by a Rust test and consumed by one console command that registers operator libraries through `ingest::register` and lets the existing `indexing` queue and workflow do the work, throttled by in-flight count and capped by `LIBRARY_CAP`. Docs-site supplements reuse `ingest::source::website`'s crawler (robots, SSRF guard, page budget) as a second fetch merged into a git version's file list. A versioned doc folder becomes its own `library_versions` row (new `docs_folder` column) of the same git ref. Answer changes are made in the parser/pipeline (titles) and in `retrieval` + `context9-core::format` (sections, token cap), gated by an `--strict` mode of `eval:run`.

**Tech Stack:** Rust 1.100 / edition 2024, `laravel-rust` 0.5 (`database-postgres`, `ai`), Postgres 17 + pgvector, Inertia/React (unchanged), GitHub Actions, bash, one Python 3 standard-library script for the seed candidates. New tools used on the implementer's machine only (installed under `/tmp/context9-m6-tools`): `cargo-audit`, `cargo-deny`; already installed: `gitleaks`, `gh`, `actionlint`. No new crate in `Cargo.toml` and no new npm package.

**Spec:** `docs/PLAN.md` §6 M6 (T38 client guides, T39 seed corpus, T40 launch readiness) and §7 (decisions 1, 2, 5, 9); the creator's M6 brief, restated in [Decisions](#decisions-this-plan-makes) so the implementer needs nothing else; `docs/COSTS.md` (capacity: about 360 libraries on 1 CU); `docs/ops/GO-LIVE.md`, `docs/ops/RUNBOOK.md`; `docs/m5/REVIEW-LEDGER.md` and `docs/m5/SUMMARY.md` ("Deferred"); the M5 review report (`/tmp/context9-m5-review-report/report.md`, summarised where used) and the production first-boot report (`/tmp/context9-firstboot-report.md`, summarised where used). Format reference: `docs/superpowers/plans/2026-12-24-context9-m5-hosting.md`.

**Amendments at execution (2026-12-25):** the seven changes this plan makes to the brief are accepted. The cap decision is made: seed 260, `LIBRARY_CAP` stays 300, 40 slots for on-demand and approvals (LAUNCH.md states it; the list stays 300, ranked). Funding tasks F1 to F5 are added before Task 27. Work happens in the `worktree` workspace; builds use `CARGO_TARGET_DIR=$SCRATCH/context9-target`, `CARGO_PROFILE_DEV_DEBUG=0` and `-j2`; the demo stack is rebuilt once, after everything else, keeping its data and a rollback image.

**Base:** `origin/main` at `9670ecd` ("docs(ops): 29 migrations on an empty database"), which is the newest commit on `origin/main` (fetched 2026-12-25) and is what runs at `https://context9.example.com`. Branch `m6-launch` is cut from it; nothing is pushed.

## Global Constraints

- Rust 1.100 (`rust-toolchain.toml`, `profile = "minimal"`), edition 2024; `laravel-rust = "0.5"`; the app crate's `[lib] name = "app"`. The compatibility surface keeps its shape (`resolve-library-id`, `query-docs`, `/api/v2/libs/search`, `/api/v2/context`, `/mcp`); everything new is an addition or a tightening. No "Context7" branding in user-visible text (client guides may name Context7 only to say the API is compatible).
- Laravel Rust APIs come from the docs bundled with the crate (`~/.cargo/registry/src/*/laravel-rust-0.5.0/docs/*.md`); read the doc a task names first and never guess from PHP Laravel. Follow `AGENTS.md` and the skills under `.agents/skills/` for the area touched (`database-and-models` for Task 9, `testing-laravel-rust-apps` for every task, `queues-and-workflows` for Task 16, `validation-and-input` for Task 10). Handlers lean and resource-oriented; comments only for a non-obvious why; `ponytail:` comments for deliberate corner-cuts that name the ceiling.
- **Tests wipe the database they run against.** Never point `DATABASE_URL` at the production database or at the demo stack (compose project `context9`, Postgres 5432, server 8091: no restart, no signal, no use of its Postgres, Ollama or worker) or at the eval stack's database. Own test database:
  `docker run -d --name context9-m6-test-pg -p 127.0.0.1:55490:5432 -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9_test --tmpfs /var/lib/postgresql/data pgvector/pgvector:pg17`
  `export DATABASE_URL=postgres://postgres:password@127.0.0.1:55490/context9_test CARGO_TARGET_DIR=/tmp/context9-m6-target TMPDIR=/tmp`
  A target directory of this worktree's own; a shared one gives stale artifacts and ICEs. All scratch (clones, eval data, seed rehearsal data, scan output, tools, node caches) under `/tmp/context9-m6-*`; if `/tmp` is not mounted, stop and report instead of writing to the internal disk. Delete what you created at the end and report what was deleted and kept.
- Do not touch production (`https://context9.example.com`, its Cloud account, database, OpenRouter key) except read-only `GET`s that Tasks 14, 15, 17 and 22 name (a docs site, the package registries, the GitHub API, the live site's public API); the demo stack on 127.0.0.1:8091; the `worktree` workspace. No `git push`, no remote branch, no tag pushed, no GitHub release, no `gh repo edit`, no visibility change, no package published. A task that needs one of them writes it into [Task 27](#task-27-owner-go-lists-and-close-out) as an owner step.
- Baseline: before Task 1 run `cargo test --workspace` and record passed/ignored counts in Task 1's commit message (the base had 853 passed, 0 failed, 3 ignored). A task never lowers the passed count.
- Every task ends green on `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` (plus `npm run types:check && npm run check` when it touches `resources/js`), then the ai-slop-cleaner pass on the files it touched (behaviour preserved; flag, don't change, anything that would change behaviour), then one commit in conventional-commit style as in `git log`.
- **Eval rule (Tasks 8, 11, 12, 13, 14).** A change that can move an answer shows, in its commit message and as a row in `docs/eval/RESULTS.md`, the numbers before and after on `eval/baseline.json`'s corpus, from `eval:run --strict` (Task 7). **No metric may drop**: every higher-is-better metric (hit@1/3/5/10, recall@5, MRR, code@10) must be at least the baseline's, and every lower-is-better one (token waste, duplicate share, history share, answer tokens) at most it, per question set and per split. A task whose change would drop one is not done: change the design, do not edit the baseline. Latency is reported, never gated.
- **Privacy and exposure rules from M5 stand** (`docs/m5/REVIEW-LEDGER.md`, `docs/SECURITY-MODEL.md`): no client address, email or token in a log, table or metric; everything reachable from outside is bounded in memory, time, disk and worker time. The one new outward fetch (a docs site) goes through the existing SSRF-guarded client, robots.txt and a page budget.
- Out of scope: paid tiers, email, private-repo indexing, a web form for the seed list, SSR, a CDN, publishing the extracted crates (`laravel-mcp`, `context9-parser`, `laravel-crawler` stay `publish = false`; decision in Task 27), Windows binaries.

## Decisions this plan makes

(So the implementer does not need to ask. Where this differs from the creator's brief, the report to the owner says so.)

1. **Seed list.** 300 libraries, ranked, in `seed/libraries.json`. Quotas by ecosystem, so one registry's size does not decide: npm 90, PyPI 60, crates.io 45, Packagist 30, Maven 30, Go 25, RubyGems 20 (a repository named by two registries counts once, for the one that ranks it higher; a freed slot goes to the next candidate of the same registry). Popularity = the registry's own download or dependents ranking (sources in Task 15). Excluded: `awesome-*` lists, applications and CLIs that are not libraries, tutorials, books, archived or private repositories, fewer than 1,000 stars, a licence `license::known` does not accept, a repository with no documentation (fewer than 10 doc files besides README and examples, unless it has a `docsUrl`). Every entry is reviewed by reading it; the exclusions and why are in `seed/EXCLUDED.md`.
2. **The seeder never exceeds the box.** `LIBRARY_CAP` (300 in production) counts every library, and the creator's 300 seeds would fill it, leaving nothing for on-demand lookups or approved submissions. So `library:seed` stops at `LIBRARY_CAP - SEED_RESERVE` libraries (`SEED_RESERVE`, default 40; `--reserve N` overrides, `0` allowed) and says how many entries wait. The list stays 300, ranked, so the owner picks at go-live: seed to 260 with the cap unchanged, or raise `LIBRARY_CAP` to 340 and seed all 300 (a measured mean library is 1,058 snippets and 11.2 KB a snippet, so 340 libraries is 4.0 GB against a 4 GB database; Task 21 recomputes this from the sample's real mean). The decision is written into the owner's list, not made by code.
3. **Operator libraries.** Seeded libraries are `LibraryOrigin::Operator` (INGEST_* caps, not ONDEMAND_*), so their licence gate is the seeder's, not the pipeline's (the pipeline checks licences of on-demand libraries only). The seeder therefore reads the repository's licence from the host API before registering (`ingest::host::find`) and refuses what `license::known` does not accept, exactly as the list validator does.
4. **Docs sites.** Only for operator libraries (seeds and `library:add`), never on-demand: an owner-declared homepage is not a licence. The URL is `context9.json` `docsUrl`, else the library's `docs_url` column (set by `library:add --docs-url` or the seed entry), else nothing. A site is crawled only when the repository's own docs are *thin*: fewer than `DOCS_SITE_THIN_FILES` (8) doc files besides the README and examples, or under `DOCS_SITE_THIN_BYTES` (60,000) bytes of them. Its pages share the default version, path-prefixed `site/`, linked to their own URL, within `DOCS_SITE_MAX_PAGES` (120) and the library's file and byte caps. Same host as the declared URL only; robots.txt and the SSRF guard apply; a site that cannot be crawled is a warning and the git docs are indexed as before. A site's content licence is not checked: accepted risk R7 (written in Task 14, `SECURITY-MODEL.md`), bounded by robots.txt, the owner-declared URL, and `disallow`/takedown, which act on the library.
5. **Versioned doc folders.** A directory is an *older version* of the docs when its name is `<base>-v<N>`, `<base>_v<N>` or `<base>.v<N>` (N digits, optional `.x` or `.<digits>`) beside a sibling `<base>` directory (`docs` and `docs-v3`; zod's `packages/docs` and `packages/docs-v3`), or when it is `versioned_docs/version-<X>` (Docusaurus) beside a `docs` directory. The sibling `<base>` stays in the default version; the versioned folder is excluded from it and indexed as version `v<N>` (label lowercased, `version-3.x` becomes `v3.x`) of the same git ref, with `docs_folder` set to the folder path. Added automatically for operator libraries within `INGEST_MAX_VERSIONS`, newest first; on-demand libraries exclude the folder from the default version and add nothing (a warning). A request with `version=v3` (or `/owner/name/v3`) is served by the existing version resolution, nothing else changes. Amended after review: the suffix form applies only when `<base>` is `docs` or `doc` (so `docs/api-v2` beside `docs/api` is not an older version), and a warning names the folders left out of the default version.
6. **Answers.** (a) A snippet whose heading is empty takes its document's title (front matter, first H1, HTML `<title>`), else a title made from its path (`README.md` and `index.*` take the parent directory's name, other files their stem, `-` and `_` as spaces, capitalised). (b) The text answer renders one block per section: the section's heading and source once, then its prose, then its code blocks; the JSON answer (`type=json`) keeps its shape. (c) The answer's token budget counts the rendered text (headings, descriptions and fences included), not the snippets' content alone; the default stays **5,000 tokens** (what Context7's clients expect), `tokens` (1,000 to 20,000, clamped) raises it on `/api/v2/context` and on `query-docs`. These three can only be shown on an `answer_tokens` metric and a rendered-answer check, so Task 7 adds both to the eval before anything changes.
7. **Releases.** `v*` tag → build (linux x86_64, linux arm64, macOS arm64) → checks → a **draft** GitHub release with notes from commits and checksums. The workflow never publishes: a human presses "Publish". `workflow_dispatch` runs everything with `dry_run: true` by default and creates no release. `docs/RELEASING.md` is written for a small model: every step has the command, the exact output that means success, and a STOP rule that hands off to a Sonnet worker with a fixed report template. The rehearsal is local (a scratch clone with a bare local `origin`), so nothing reaches GitHub; the first real run of the workflow is the owner's, as a dry run, listed in Task 27.
8. **Open-sourcing is prepared, not performed.** The history scan, the author check and the tree scrub run on scratch clones; `.mailmap` or a history rewrite is the owner's choice (the work address `ryanchan.tc@gmail.com` is on 16 of 220 commits). Docs under `docs/superpowers/` and `docs/m5/` stay (they are the design history) with local paths replaced by `$SCRATCH` and the demo and worktree notes removed; old commits keep their old text, which holds no secret.
9. **Loose-end fixes.** CI: `rustup component add rustfmt clippy` as a step (not `components` in `rust-toolchain.toml`, which would make Cloud's build install them too). Node: `.node-version` and `.nvmrc` say `22`, `engines` drops `>=26`, and the build command prints `node -v` so the Cloud log shows what ran. `hostile.sh` check 1: allowance follows elapsed time. django: an operator-added library already gets the higher limit; the production django is an **on-demand** library that hit `ONDEMAND_MAX_FILES=500`, so the fix is `library:adopt` (Task 3), not a new limit. Alerts webhook stays optional, documented as such (Task 22).

## Review Focus

Failure modes the brief implies that no feature task would otherwise test. Each has a test in the owning task.

1. A seed list entry that is a fork, a rename, a typo'd repository, a duplicate under two registries, or whose licence changed since curation: refused or skipped with a reason, never registered (Tasks 10, 16).
2. The seeder run twice, interrupted, or against a database that already holds half the list: no duplicate, no re-index of a served library, no run past the cap; failures listed, retried only with `--retry-failed` (Task 16).
3. A docs site that is huge, redirects off its host, forbids crawling in robots.txt, times out, or answers 404 for every page: bounded, a warning, git docs still indexed (Task 14).
4. A repository whose `docs-v3` has no `docs` sibling, a folder named `docs-v` or `docs-vX`, two folders mapping to one label, or 20 versioned folders: no version invented, no collision, capped (Task 13).
5. A section with a heading longer than the title cap, a README with no H1 and no path (a website page with no title), or a heading that repeats in one file: a non-empty, one-line title, and two distinct sections stay two blocks (Tasks 11, 12).
6. `tokens=0`, `tokens=-5`, `tokens=abc`, `tokens=10000000`: a clamp or a 4xx as the contract says, never a panic or an unbounded answer; a single snippet bigger than the budget is cut, not dropped (Task 8).
7. A release tag that does not match `Cargo.toml`, an empty commit range, a commit subject with backticks or `$(…)`: the workflow stops before building, and the notes script prints text, never executes it (Task 19).
8. The tree scrub misses a path form (`/Users/…`, `~/…/secrets`, `127.0.0.1:8091`, a Windows path) or deletes legitimate text: `tests/public_tree.rs` fails on the first and the allowlist is explicit for the second (Task 24).
9. `gitleaks` finds test fixtures shaped like secrets (the M5 review saw some): each is allowlisted by path and fingerprint with a reason, never by a blanket rule (Task 25).
10. `library:adopt` on a library that is not on-demand, is disallowed, or is taken down: a refusal, never a way back for a takedown (Task 3).

---

## File Map

```
rust-toolchain.toml unchanged; .github/workflows/ci.yml, .node-version, .nvmrc, package.json (engines)                    (T1)
deploy/hostile.sh                                   check 1's allowance follows elapsed time                              (T2)
src/console/library.rs                              library:adopt, library:add --docs-url                                 (T3, T9)
src/http/handlers/admin/{mod,submissions,libraries,takedowns}.rs   /admin as resources (was handlers/admin.rs)              (T4)
deploy/compose.prod.yaml, deploy/check-compose.sh   TRUSTED_PROXIES is the edge's own address                             (T5)
tests/retrieval.rs (bench_100k_hnsw), docs/COSTS.md small-share recall and recipe                                         (T6)
src/eval/{run,metrics}.rs, src/console/eval.rs, scripts/eval-stack.sh, scripts/eval-m6.sh   --strict, answer_tokens, own stack (T7)
crates/context9-core/src/format.rs, src/retrieval/{pack,search}.rs, src/http/handlers/context.rs, src/mcp_tools.rs   sections, tokens (T8, T12)
src/ingest/pipeline.rs (or src/ingest/title.rs)     heading fallback                                                      (T11)
database/migrations/2026_12_31_100000_docs_url_and_docs_folder.rs, src/models/{library,library_version}.rs   columns       (T9)
src/ingest/repo_config.rs, src/ingest/versions.rs, src/ingest/git.rs   docsUrl, versioned folders                         (T9, T13)
src/ingest/source/{mod,website,docs_site}.rs, src/config/ingest.rs   docs-site supplement                                 (T14)
src/seed/{mod,list}.rs, tests/seed_list.rs          seed list schema and validator                                        (T10)
seed/{libraries.json,README.md,EXCLUDED.md}, scripts/seed-candidates.py   the list                                        (T15)
src/console/seed.rs, src/config/seed.rs             library:seed (T16), seed:check (T17)
docs/m6/SEED-REHEARSAL.md, scripts/seed-rehearsal.sh   local rehearsal and quality report; COSTS.md section                (T18, T21)
.github/workflows/release.yml, scripts/release-{notes,check}.sh, tests/release_files.rs   (T19)
docs/RELEASING.md, docs/m6/RELEASE-REHEARSAL.md, scripts/release-rehearsal.sh                                             (T20)
LICENSE, README.md, docs/CLIENTS.md, public/llms.txt, CONTRIBUTING.md, CODE_OF_CONDUCT.md, SECURITY.md, .github/ISSUE_TEMPLATE/*, .github/PULL_REQUEST_TEMPLATE.md, tests/public_docs.rs   (T22; dependabot T23)
scripts/public-scan.sh, tests/public_tree.rs        the scrub and its guard                                               (T24)
.gitleaks.toml, scripts/history-scan.sh, docs/m6/HISTORY-SCAN.md                                                          (T25)
deny.toml, docs/m6/AUDIT.md, ci.yml audit job                                                                             (T26)
docs/ops/GO-PUBLIC.md, docs/ops/LAUNCH.md, docs/m6/{SUMMARY,REVIEW-LEDGER}.md, tests/m6_ledger.rs   owner lists, close-out    (T27)
(T28 is the independent review)
```

---

### Task 1: CI toolchain components and the Node pin

**Files:**
- Modify: `.github/workflows/ci.yml`, `package.json` (`engines`), `docs/ops/LARAVEL-CLOUD.md` (Commands), `docs/ops/GO-LIVE.md` (step 2 build command)
- Create: `.node-version`, `.nvmrc` (both the single line `22`)
- Test: `tests/deploy_files.rs` (add two tests)

**Interfaces:** Produces: `ci.yml` job `rust` with a step named `Install rustfmt and clippy` before `Check formatting`.

Why: CI died at `cargo fmt --all --check` because `rust-toolchain.toml` (`channel = "1.100"`, `profile = "minimal"`) overrides `dtolnay/rust-toolchain`'s components. Cloud built with Node 26 because `engines` allows `>=26.0.0` and nothing pins one.

- [ ] **Step 1: Write the failing tests** in `tests/deploy_files.rs`: `ci_installs_the_components_it_runs` (the rust job's steps contain `rustup component add rustfmt clippy` and it comes before the step that runs `cargo fmt`) and `node_is_pinned_to_22` (`.node-version` and `.nvmrc` read `22`; `package.json` `engines.node` equals `^22.18.0 || ^24.11.0`; `ci.yml` uses `node-version: 24` or `22` only, no `>=26`). Parse the workflow as YAML with the `serde_yaml`-free approach the file already uses for compose (read it as text and assert on lines).
- [ ] **Step 2: Run** `cargo test --test deploy_files ci_installs node_is_pinned` → FAIL.
- [ ] **Step 3: Implement.** Add the step; create the two files; edit `engines`; in the docs change the build command to `node -v && npm ci --audit false` and say the Cloud build log's first line must read `v22.x` (Cloud's dashboard Node setting, if it ignores `.node-version`, is the owner's step, Task 27). Run `actionlint` and expect no output.
- [ ] **Step 4: Run** `cargo test --test deploy_files` and `npm ci && npm run build` (still green on Node 22 and 24) → PASS.
- [ ] **Step 5: Commit** `fix(ci): install rustfmt and clippy; pin Node 22`.

**Done when:** `actionlint` is silent, the two tests pass, and `cargo fmt --all --check` is exit 0 locally with the repository's own toolchain file (run it as CI will: `rustup component add rustfmt clippy` first).

### Task 2: `hostile.sh` check 1 follows elapsed time

**Files:**
- Modify: `deploy/hostile.sh` (`check_1`, the `--remote` branch), `docs/m5/REHEARSAL.md` (a line)
- Test: `tests/deploy_files.rs` (`hostile_check_1_allows_for_the_time_it_took`)

**Interfaces:** Produces: a shell function `allowance <seconds> <rate_per_minute=60>` printing `ceil(seconds * rate / 60)`; check 1 passes when `lowest <= 60 - answered + allowance(elapsed) + 1`.

The production first-boot run failed check 1 only on margin: 20 requests took 7.3 s, about 6 tokens refilled, the counter stopped at 46 and the script wanted 43 or lower. Forging bought nothing (the trace showed 59 down to 46 with and without the header).

- [ ] **Step 1: Write the failing test.** Extract the arithmetic into `allowance()` in `deploy/hostile.sh` guarded so that `source`-ing the file with `HOSTILE_SOURCE_ONLY=1` defines functions without running checks. Test (Rust, spawning `bash -c`): `allowance 7 60` prints `7`, `allowance 0 60` prints `0`, and the first-boot trace (`answered=20`, `lowest=46`, `elapsed=8`) passes the predicate while `lowest=59` (counter never moved) fails it.
- [ ] **Step 2: Run** the test → FAIL (no function).
- [ ] **Step 3: Implement** with `SECONDS`-based elapsed time around the loop; keep the local-rehearsal branch's behaviour unchanged.
- [ ] **Step 4: Run** the test → PASS; `bash -n deploy/hostile.sh`; `shellcheck` if installed.
- [ ] **Step 5: Commit** `fix(deploy): hostile check 1 allows for the refill during its own run`.

**Done when:** the predicate accepts the recorded production trace and rejects "no counting".

### Task 3: `library:adopt` (django and the operator limits)

**Files:**
- Modify: `src/console/library.rs`, `docs/QUICKSTART.md` ("On-demand libraries": the `library:remove` then `library:add` sentence), `docs/ops/RUNBOOK.md`
- Test: `tests/library_commands.rs`

**Interfaces:** Produces: `#[command("library:adopt")] pub async fn adopt(slug: String, sync: bool, console: &mut Console) -> laravel::Result<()>`. Consumes: `Library::origin`, `LibraryOrigin`, `Takedown` (as the pipeline's `withdrawn` uses it).

Why: django on production is an on-demand library; its 682 `.txt` files pass `ONDEMAND_MAX_FILES` (500), so it stays on full text. `Ingest::for_library` already gives operator libraries `INGEST_MAX_FILES` (2000). The operator needs a way to take responsibility for an on-demand library without `library:remove` (which also drops its versions).

- [ ] **Step 1: Write failing tests** in `tests/library_commands.rs`: `adopt_makes_an_on_demand_library_the_operators` (origin becomes `Operator`, its default version is queued again, `Ingest::for_library(&library).max_files == Ingest::current().max_files`); `adopt_refuses_an_operator_library` ("already the operator's"); `adopt_refuses_a_disallowed_or_taken_down_library` (state `Disallowed`, and a `Takedown` row for its repo URL: error naming the reason, origin unchanged); `adopt_checks_the_licence_first` (an on-demand library whose stored licence is not `license::known` is refused with `license::not_indexed`'s text, since operator libraries skip the pipeline's licence gate).
- [ ] **Step 2: Run** `cargo test --test library_commands adopt` → FAIL.
- [ ] **Step 3: Implement** `adopt`: load by normalized slug; refuse per the tests; set `origin = Operator` in one `update!`, start the default version's run (same helper `library:reindex` uses, `--sync` to run inline). Its on-demand submissions row, if any, is left alone.
- [ ] **Step 4: Run** `cargo test --test library_commands` → PASS.
- [ ] **Step 5: Docs** replace "run `library:remove` and then `library:add`" with "run `library:adopt` (or remove and add)". **Commit** `feat(library): library:adopt hands an on-demand library to the operator`.

**Done when:** the four tests pass; the doc names the command; django's recipe (`context9-server library:adopt /django/django`) is in the owner list of Task 27.

### Task 4: `/admin` as focused resource modules

**Files:**
- Modify: `src/http/handlers/admin.rs` → split into `src/http/handlers/admin/mod.rs`, `submissions.rs` (`approve`, `reject` become `update`, `destroy` on `/admin/submissions/{id}`), `libraries.rs` (disallow), `takedowns.rs` (`store`); `src/routes/web.rs`; `docs/SECURITY-MODEL.md` (the route list)
- Test: `tests/web_pages.rs`, `tests/moderation.rs` (existing; add `admin_routes_are_resources`)

**Interfaces:** Consumes: the current handlers `approve`, `reject`, `disallow`, `takedown` in `admin.rs`. Produces: the routes `POST /admin/submissions/{id}/approval` (store), `POST /admin/submissions/{id}/rejection` (store), `POST /admin/libraries/{slug}/disallowance` (store), `POST /admin/takedowns` (store); each a `store` in a module named for the noun; behaviour, CSRF, the operator check and the flash texts unchanged. The old paths answer 404 (they were never public documentation; the page forms are updated in the same commit).

AGENTS.md asks for CRUD actions and focused sub-resource modules instead of custom verbs; the M5 review listed `/admin/*` as a nit and the close-out deferred it.

- [ ] **Step 1: Write the failing test** `admin_routes_are_resources` in `tests/moderation.rs`: for each new route a signed-in operator's CSRF-bearing POST works (reuse the existing helpers of the tests that cover approve/reject/disallow/takedown), a non-operator gets 403, a missing CSRF gets 403, and each old path (`/admin/approve`, …) answers 404.
- [ ] **Step 2: Run** it → FAIL. **Step 3: Implement** the split; point the forms in `resources/js/pages/admin/*.tsx` at the new paths; `npm run types:check && npm run check`; update the routes list in `SECURITY-MODEL.md`.
- [ ] **Step 4: Run** `cargo test --test moderation --test web_pages --test web_shell` → all PASS (existing tests updated only for the paths).
- [ ] **Step 5: Commit** `refactor(admin): moderation actions as resources`.

**Done when:** no function named after a verb is left in `src/http/handlers/admin/`; every pre-existing moderation test passes with only its URL changed.

### Task 5: Self-host `TRUSTED_PROXIES` is the edge's own address

**Files:**
- Modify: `deploy/compose.prod.yaml` (the `c9` network gets a fixed `ipam` subnet, `edge` gets `ipv4_address`; the app services' `TRUSTED_PROXIES` becomes that one `/32`), `deploy/.env.production.example`, `deploy/check-compose.sh`, `docs/QUICKSTART.md` (Hosting), `docs/m5/REVIEW-LEDGER.md` (a row)
- Test: `tests/deploy_files.rs` (`self_host_trusts_only_the_edge`)

**Interfaces:** Produces: the compose service `edge` (Caddy) with `ipv4_address: 172.28.0.2` on a network `subnet: 172.28.0.0/24`; `TRUSTED_PROXIES: 172.28.0.2/32` on `server`, `worker`, `worker-ondemand`, `scheduler`.

- [ ] **Step 1: Failing test** `self_host_trusts_only_the_edge`: parse `deploy/compose.prod.yaml` the way the file's other tests do; assert every app service's `TRUSTED_PROXIES` is a `/32` equal to the `edge` service's `ipv4_address`, that address lies inside the network's subnet, and no service other than `edge` pins an address.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test --test deploy_files` and `deploy/check-compose.sh` → PASS; if Docker is available run `deploy/rehearse.sh`'s client-IP check only (`deploy/hostile.sh 1`) against the self-host profile and record the output in `docs/m6/SUMMARY.md` later (Task 27); if it cannot run, say so there.
- [ ] **Step 5: Commit** `fix(deploy): self-host trusts the edge's address, not the subnet`.

**Done when:** the test passes and the ledger row "M5 deferred: self-host TRUSTED_PROXIES" says what pinned it.

### Task 6: HNSW recall on a version that is a small share of the table

**Files:**
- Modify: `tests/retrieval.rs` (`bench_100k_hnsw` stays ignored; add `bench_small_share_hnsw`, ignored), `docs/COSTS.md` ("HNSW" recipe and the Growth-trigger row)
- Test: the ignored bench itself, run once by hand

**Interfaces:** Consumes: the typed expression index from the recipe (`((embedding::vector(1024))) WHERE vector_dims(embedding) = 1024`). Produces: a measured recall and the settings that restore it.

M5's open item: the recipe was measured only where the version filter matched 82 to 100 % of the rows; pgvector applies `library_version_id = …` after the index scan, so a version that is 10 % of the table gets about `ef_search × 0.1` candidates at the default `hnsw.ef_search` of 40.

- [ ] **Step 1: Write the bench** `bench_small_share_hnsw` (`#[ignore]`): 200,000 rows of clustered synthetic vectors at 1024 dimensions across 20 versions (one version 10 %, one 1 %), build the expression index, then for 50 queries taken from the small versions compare the top 50 of an exact scan with the index's under three settings: default; `hnsw.ef_search = 100`; `hnsw.iterative_scan = relaxed_order` with `ef_search = 100`. Print recall per version share. Use a throwaway Postgres on `127.0.0.1:55491` of your own (`--shm-size`, `maintenance_work_mem = 1GB`; 7 GB Docker memory limits the row count: lower it, keep the ratios, and say so).
- [ ] **Step 2: Run** `cargo test --test retrieval bench_small_share_hnsw -- --ignored --nocapture` and keep the output.
- [ ] **Step 3: Write the result** into `docs/COSTS.md`: the recall table, and the recipe's settings (required `hnsw.iterative_scan` and `ef_search >= RETRIEVAL_CANDIDATES` if the default fails; `SHOW` of the pgvector version Cloud's database reports is an owner check, put it in Task 27's list).
- [ ] **Step 4: Commit** `docs(costs): HNSW recall for a small-share version, measured`.

**Done when:** `COSTS.md` states a measured recall for 10 % and 1 % shares under each setting, and what the recipe requires; the bench compiles in the normal test build (`cargo test --no-run`).

### Task 7: The strict eval, `answer_tokens`, and an eval stack of its own

**Files:**
- Modify: `src/eval/run.rs` (`Summary` gains `answer_tokens` mean and p95; `regressions` gains a strict mode), `src/eval/metrics.rs`, `src/console/eval.rs` (`--strict`, `--rendered`), `scripts/eval-stack.sh` (`EVAL_PROJECT`, `EVAL_PG_PORT`, `EVAL_OLLAMA_PORT` overrides), `docs/eval/README.md`
- Create: `scripts/eval-m6.sh`
- Test: `tests/eval_metrics.rs`, `tests/eval_run.rs`

**Interfaces:**
- Produces: `pub fn run::strict_regressions(report: &Report, baseline: &Report) -> Vec<String>` (one line per metric that is worse on the questions both reports scored; higher-is-better: hit@1, hit@3, hit@5, hit@10, recall@5, MRR, code@10; lower-is-better: token waste, duplicate token share, history token share, `answer_tokens`), the same per split and per library. A question in only one report is listed under `only_in_new` / `only_in_baseline`, never compared.
- Produces: `Summary.answer_tokens: f64` and `answer_tokens_p95: f64` (`#[serde(default)]`, so `eval/baseline.json` still loads), measured on the **rendered** text answer with the tokenizer `context9_parser::count_tokens`.
- Produces: `eval:run --strict --baseline <file>`: prints the table, then the before/after rows in `RESULTS.md`'s format, exits 1 listing every regression.

- [ ] **Step 1: Failing tests.** `tests/eval_run.rs`: `strict_flags_a_lower_hit_at_1` (a report equal to the baseline except one question's rank 1 → 2: one line naming `hit@1`), `strict_flags_more_answer_tokens` (the same with `answer_tokens` +1), `strict_ignores_questions_in_one_report_only` (`only_in_new` listed, not compared), `strict_passes_equal_reports`, `an_old_baseline_without_answer_tokens_still_loads` (deserialize `eval/baseline.json`; `answer_tokens == 0.0`, and strict does not compare it when the baseline has 0).
- [ ] **Step 2: Run** `cargo test --test eval_run --test eval_metrics` → FAIL.
- [ ] **Step 3: Implement** the above; `eval:run` renders each answer through `context9_core::format::format_context` (the same call the HTTP handler makes) to count `answer_tokens`.
- [ ] **Step 4: The eval stack.** In `scripts/eval-stack.sh` make the container names, ports and data dir env-overridable, defaults unchanged. `scripts/eval-m6.sh` does, in order, and is safe to re-run: `pg_dump -Fc` (read-only) of the existing eval database into `/tmp/context9-m6-eval/` (the M5 review did the same; if it is not running or the dump fails, fall back to `scripts/eval-stack.sh index` on the own stack, about an hour of CPU), start its own `context9-m6-eval-pg` on 55492 and `context9-m6-eval-ollama` on 55493, restore, run `eval:check`, then `eval:run --out eval/runs/m6-before.json`.
- [ ] **Step 5: Record "before".** Run `scripts/eval-m6.sh`; `eval/runs/m6-before.json` must equal `eval/baseline.json` on every metric but latency and the new fields (`--baseline eval/baseline.json --max-drop 0.0` exit 0). If it does not, **stop**: the corpus or the Ollama model differs from the baseline's, and no later "no drop" claim holds. Write the `answer_tokens` mean and p95 of the unmodified code into `docs/eval/RESULTS.md` as row "M6 B1 (before)".
- [ ] **Step 6: Commit** `feat(eval): --strict compares every metric; answer_tokens; an eval stack of its own` including the before numbers.

**Done when:** the tests pass; `eval/runs/m6-before.json` is committed with every metric of `eval/baseline.json` reproduced; the docs say how to run `eval-m6.sh`.

### Task 8: Rendered-answer token budget and the `tokens` parameter

**Files:**
- Modify: `src/retrieval/pack.rs`, `src/retrieval/search.rs` (`query_or_request`, `query_served` take `Tokens`), `src/http/handlers/context.rs` (`ContextParams.tokens`), `src/mcp_tools.rs` (`QueryDocs`), `crates/context9-core/src/tools.rs` (the tool's input schema text), `src/retrieval/cache.rs` (the key already holds the budget), `docs/CONTRACT.md`, `docs/QUICKSTART.md`
- Test: `tests/retrieval.rs`, `tests/api_v2.rs`, `tests/mcp_tools.rs`, `tests/cache_response.rs`

**Interfaces:** Produces: `pub const DEFAULT_TOKEN_BUDGET: u32 = 5000;` (unchanged), `pub const MIN_TOKEN_BUDGET: u32 = 1000; pub const MAX_TOKEN_BUDGET: u32 = 20_000;`, `pub fn clamp_budget(requested: Option<i64>) -> u32` (`None` → default; below min → min; above max → max). `pack(ranked, token_budget)` now charges each snippet its **rendered cost**: `count_tokens` of the text `format_context` would emit for it (heading once per section, source line, description, fence), not `token_count` alone. `Task 12` changes what a section costs; this task fixes the accounting.

- [ ] **Step 1: Failing tests.** `tests/retrieval.rs`: `the_rendered_answer_fits_the_budget` (index a fixture library of 40 sections, ask with the default budget: `count_tokens(format_context(answer)) <= 5000`; today's code fails it because headings and fences are uncounted), `a_single_snippet_over_the_budget_is_cut_not_dropped`. `tests/api_v2.rs`: `tokens_raises_the_default` (`tokens=12000` returns more snippets than the default on the same library), `tokens_is_clamped` (`0`, `-5` → 1,000-token answer; `10000000` → at most 20,000; `abc` → 400 with the existing `ApiError` body for a bad parameter, as `libraryId` is validated). `tests/mcp_tools.rs`: `query_docs_accepts_tokens`. `tests/cache_response.rs`: `different_budgets_are_different_cache_entries`.
- [ ] **Step 2: Run** them → FAIL. **Step 3: Implement.** MCP `tokens` is an optional integer in the tool's schema with the description "Maximum tokens of documentation to return (default 5000)."
- [ ] **Step 4: Eval.** `scripts/eval-m6.sh` then `eval:run --strict --baseline eval/runs/m6-before.json --out eval/runs/m6-task8.json`. Required: no metric worse than before; `answer_tokens` mean and p95 at most the 5,000-token budget and lower than before. If hit@k falls because rendered accounting fits fewer snippets, raise nothing: instead keep the **content** cap as it was and add the rendered cap on top only for the *text* answer's trailing snippets (the eval scores the first ten, so a trailing cut cannot move hit@k); show that in the row.
- [ ] **Step 5: Commit** `feat(retrieval): the default answer is capped by rendered tokens; tokens raises it` with the before/after in the message and a row in `docs/eval/RESULTS.md`.

**Done when:** the six tests pass, `--strict` exits 0, and the row shows `answer_tokens` before → after.

### Task 9: Columns for docs sites and versioned folders

**Files:**
- Create: `database/migrations/2026_12_31_100000_docs_url_and_docs_folder.rs`
- Modify: `src/models/library.rs` (`docs_url: Option<String>`), `src/models/library_version.rs` (`docs_folder: Option<String>`), `src/ingest/repo_config.rs` (`docs_url: Option<String>`, JSON `docsUrl`; invalid URLs warned and dropped), `src/console/library.rs` (`library:add --docs-url`), `docs/QUICKSTART.md` (`context9.json` table)
- Test: `tests/models.rs`, `tests/repo_config.rs`, `tests/library_commands.rs`, `tests/ledger.rs` (migration count in `docs/ops/GO-LIVE.md`: "29 migrations" becomes 30; the file says so in two places)

**Interfaces:** Produces: nullable `libraries.docs_url` (≤ 500 chars) and `library_versions.docs_folder` (≤ 300 chars); `RepoConfig.docs_url`; the validation function `repo_config::docs_url(raw: &str) -> Option<Url>`: `https` only, a host that is not an IP literal, no credentials, no fragment, at most 500 characters. Forward-only, additive (old code runs on the new schema; RUNBOOK's rollback rule holds).

- [ ] **Step 1: Failing tests.** `repo_config::docs_url_must_be_plain_https` (`http://`, `https://user:pw@x`, `https://127.0.0.1/`, `https://[::1]/` → `None`; `https://serde.rs/` → `Some`); `models::new_columns_default_to_none`; `library_commands::add_takes_a_docs_url` (`--docs-url https://serde.rs/` stores it; a bad one fails before registering anything).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement**; the migration follows the style of `2026_12_30_150000_add_submission_repo_facts.rs`. **Step 4: Run** `cargo test --workspace` and `scripts/check-deploy-step.sh` (forward-only check) → PASS; update the migration count in GO-LIVE and RUNBOOK.
- [ ] **Step 5: Commit** `feat(models): docs_url and docs_folder`.

**Done when:** tests pass, the count in the docs matches `migrate` on an empty database (run `context9-server migrate --force` against your test DB and read "30 migrations ran.").

### Task 10: Seed list schema and its validator

**Files:**
- Create: `src/seed/mod.rs`, `src/seed/list.rs`, `seed/README.md`, `tests/fixtures/seed/ok.json`, `tests/fixtures/seed/bad-*.json` (one per refusal), `tests/seed_list.rs`
- Modify: `src/lib.rs` (`pub mod seed;`)

**Interfaces:** Produces:
```rust
pub struct Entry { pub repo: String /* owner/name, lowercase */, pub registries: Vec<Ranked>, pub docs_url: Option<String>, pub license: String /* SPDX id */, pub stars: i64, pub note: Option<String> }
pub struct Ranked { pub registry: Registry, pub name: String, pub rank: u32 }
pub struct SeedList { pub generated: String /* date */, pub entries: Vec<Entry> }   // entries are in priority order
pub fn parse(json: &[u8]) -> Result<SeedList, Vec<Problem>>
pub fn check(list: &SeedList, expect: Expect) -> Vec<Problem>      // Expect { total: usize, quotas: BTreeMap<Registry, usize> }
pub enum Problem { /* Duplicate(repo), BadRepo(..), UnknownLicense(..), Excluded(name pattern), NoRegistry(..), OverQuota(..), Count{..}, BadDocsUrl(..) */ }
```
`Registry` is `ondemand::registry::Registry`. The JSON file is `{ "generated": "2026-12-26", "entries": [ … ] }`; field names camelCase (`docsUrl`).

- [ ] **Step 1: Failing tests** in `tests/seed_list.rs`, each loading a fixture: `a_good_list_parses`, `a_duplicate_repo_is_a_problem` (also case-insensitive and `.git`-suffixed), `a_repo_must_be_owner_slash_name_on_github`, `a_licence_context9_does_not_index_is_a_problem` (uses `license::known`), `awesome_lists_and_tutorials_are_excluded` (`awesome-*`, `*-tutorial`, `*-examples`, `learn-*`, `*-book`, names listed in `seed/README.md`'s rules), `every_entry_names_a_registry_and_a_rank`, `a_docs_url_must_pass_repo_config_docs_url`, `quotas_are_checked` (`Expect` totals), `fewer_than_1000_stars_is_a_problem`. And the real file: `the_committed_list_is_valid` — **ignored until Task 15 lands the file** (`#[ignore = "Task 15"]`; Task 15 removes the attribute).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** `parse` and `check` (pure functions, no I/O, no network). **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(seed): the seed list's schema and validator`.

**Done when:** each problem has a fixture and a test; `seed/README.md` states the rules of Decision 1 verbatim (the test reads the exclusion patterns from `src/seed/list.rs`, and the README mirrors them, checked by a test that every pattern string appears in the README).

### Task 11: Snippets without a heading take the document's or the path's title

**Files:**
- Modify: `crates/context9-parser/src/lib.rs` (`parse*` unchanged), `src/ingest/pipeline.rs` where parsed snippets are stored (add `fn fallback_title(doc_title: Option<&str>, path: &str) -> String` in a new `src/ingest/title.rs`), `crates/context9-parser/tests/` as needed
- Test: `tests/ingest_git.rs`, `tests/ingest_website.rs`, `src/ingest/title.rs` unit tests

**Interfaces:** Produces: `ingest::title::fallback_title(doc_title: Option<&str>, path: &str) -> String`: the document title if it is non-empty after `clean`, else the path-derived one from Decision 6a, capped at the parser's `MAX_TITLE_CHARS`, one line, never empty (the last resort is the path itself). Applied to every snippet whose title is empty, for git, website, llms.txt and OpenAPI documents; `snippets.title` is never empty for a stored snippet.

serde's first snippet had an empty title in the live answer (its README has no H1).

- [ ] **Step 1: Failing tests** (`title.rs` unit tests plus one fixture each in `tests/ingest_git.rs` and `tests/ingest_website.rs`): `readme_without_h1_takes_the_parent_directory` (`serde/README.md` → "Serde"; root `README.md` → the library's title), `docs_getting_started_md_becomes_getting_started` (`docs/getting-started.md` → "Getting started"), `index_pages_take_the_directory` , `a_front_matter_title_wins`, `an_overlong_path_title_is_cut`, `a_website_page_without_a_title_uses_its_url_path`, and the fixture check: after indexing a repo whose README has code but no heading, `SELECT count(*) FROM snippets WHERE title = ''` is 0.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** Already-indexed libraries keep empty titles until re-indexed (`library:reindex`); the owner list (Task 27) re-indexes the live ones, and the seeder starts fresh.
- [ ] **Step 4: Eval** with `scripts/eval-m6.sh` (re-index the corpus first: `library:reindex --sync` for serde and picocolors, which have headingless snippets; `eval:check` must still list every expected section) then `eval:run --strict --baseline eval/runs/m6-before.json --out eval/runs/m6-task11.json`: no metric worse.
- [ ] **Step 5: Commit** `feat(ingest): a snippet without a heading takes its document's title` with the eval row in `RESULTS.md`.

**Done when:** tests pass and the strict eval exits 0; the commit message lists how many corpus snippets had an empty title before (query it) and 0 after.

### Task 12: One block per section in the text answer

**Files:**
- Modify: `crates/context9-core/src/format.rs` (`format_context`), `crates/context9-core/src/dto.rs` if a section type is needed, `src/retrieval/search.rs` (group after ranking), `docs/CONTRACT.md` (the text answer's shape)
- Test: `crates/context9-core/tests/`, `tests/retrieval.rs`, `tests/api_v2.rs`

**Interfaces:** Consumes: Task 8's rendered accounting. Produces: `pub fn format_context(snippets: &[ContextSnippet], note: Option<&str>) -> String` renders consecutive snippets of the same section (same source URL and same title; the retrieval collapse already yields at most one prose and one code snippet per section) as **one** block: `### {title}`, `Source: {url}`, the prose, then each code block in a fence with its language. Blocks keep rank order of their best snippet. `type=json` is unchanged (a snippet list). `pack` charges a section's heading and source line once.

- [ ] **Step 1: Failing tests.** `crates/context9-core/tests/format.rs`: `a_sections_prose_and_code_share_one_heading` (two snippets, same title and url → one `### ` line, one `Source:` line), `different_sections_with_one_title_stay_apart` (same title, different urls → two blocks; the R2 case), `rank_order_follows_the_best_snippet`. `tests/api_v2.rs`: `the_text_answer_has_one_heading_per_section` on a fixture library (count `### ` equals distinct sections) and `json_answers_keep_their_shape` (the existing shape test, unchanged).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** The Context7 client reads the text answer as one string, so only structure within it changes; run `docs/smoke.md`'s client check (`scripts/demo.sh`'s unmodified-client step, against your own stack, never port 8091) and record that it still parses.
- [ ] **Step 4: Eval** as in Task 11 (`m6-task12.json`): hit@k and MRR identical (ranking untouched), `answer_tokens` lower, duplicate share not higher.
- [ ] **Step 5: Commit** `feat(format): one block per section in the text answer`.

**Done when:** tests pass, strict eval exits 0, and the row shows `answer_tokens` before → after for Tasks 8 and 12 separately.

### Task 13: Versioned doc folders are older versions

**Files:**
- Create: `src/ingest/doc_folders.rs`
- Modify: `src/ingest/git.rs` (`doc_files` skips versioned folders for the default version; a version with `docs_folder` indexes only that folder), `src/ingest/versions.rs` (`sync_folders`), `src/ingest/pipeline.rs` (calls it after the default run, operator libraries only), `src/ingest/mod.rs`, `docs/QUICKSTART.md`
- Test: `tests/versions_index.rs`, `tests/ingest_git.rs`, unit tests in `doc_folders.rs`

**Interfaces:** Produces:
```rust
pub struct VersionedFolder { pub path: String /* "packages/docs-v3" */, pub label: String /* "v3" */, pub base: String /* "packages/docs" */ }
pub fn detect(dirs: &[String]) -> Vec<VersionedFolder>   // dirs: every directory path of the checkout's doc roots, '/'-separated
pub fn in_folder(path: &str, folders: &[VersionedFolder]) -> bool
```
`versions::sync_folders(library: &Library, folders: &[VersionedFolder]) -> laravel::Result<Synced>` adds a `library_versions` row per folder (`label`, `git_ref = library's default ref`, `docs_folder = path`, `source = Folder`, queued) within `INGEST_MAX_VERSIONS`, newest N first; labels that collide are skipped with a warning. A version with `docs_folder` runs the git fetch and keeps only files under that folder.

- [ ] **Step 1: Failing unit tests** in `doc_folders.rs`: `docs_v3_beside_docs`, `zod_layout` (`packages/docs`, `packages/docs-v3`), `underscore_and_dot_forms`, `a_folder_without_its_base_is_not_a_version` (`docs-v3` alone), `docs_v_and_docs_vx_are_not_versions`, `docusaurus_versioned_docs` (`versioned_docs/version-3.x` beside `docs` → label `v3.x`), `two_folders_one_label_keeps_the_first`, `at_most_n_newest`. Integration (`tests/ingest_git.rs`, local fixture repo as the existing tests build): `the_default_version_leaves_docs_v3_out` (no snippet of the default version has a path under `docs-v3/`), `docs_v3_is_indexed_as_version_v3` (a `library_versions` row `v3` with `docs_folder`, its snippets only from that folder), `an_on_demand_library_adds_no_folder_version_but_still_leaves_it_out` (warning present).
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** Version ordering and `latest` fallback in `src/retrieval/` are unchanged; add one test in `tests/version_resolution.rs`: `version_v3_resolves_the_folder_version` and `an_unknown_version_still_falls_back_to_latest_with_a_note`.
- [ ] **Step 4: Eval corpus.** Add `eval/questions/zod.json` (at least 9 questions, 3 asking about v3 behaviour and 6 about v4, in the existing schema; written by us from the pinned docs) and zod pinned in `eval/libraries.json` (the newest release tag with a `docs-v3` folder; `eval:check` licence column filled). Index it on the own eval stack. Run `eval:run --strict --baseline eval/runs/m6-before.json --out eval/runs/m6-task13.json`: the original 127 questions: no metric worse (zod's are `only_in_new`, listed). Show zod's own numbers *with the folder logic off* (the code path guarded by `INGEST_VERSIONED_FOLDERS=false`, default true, removable after this task) and on: v4 questions' hit@5 up or equal, v3 questions answered with `version=v3`.
- [ ] **Step 5: Commit** `feat(ingest): versioned doc folders become older versions`.

**Done when:** tests pass; strict eval exits 0 on the original questions; the zod before/after is in `RESULTS.md`; the guard env var is documented as a rollback switch.

### Task 14: A docs site supplements thin repository docs

**Files:**
- Create: `src/ingest/source/docs_site.rs`
- Modify: `src/ingest/source/website.rs` (split `fetch_website(library)` into `fetch_website(library)` and `pub async fn crawl(start: &Url, budget: Budget, config: &Ingest) -> laravel::Result<Fetch>`; behaviour of the website kind unchanged), `src/ingest/source/mod.rs` (`Fetch` gains `attached: Vec<Checkout>` keeping the site's scratch directory alive until the run ends), `src/ingest/git.rs` (calls `docs_site::supplement` after `doc_files`), `src/config/ingest.rs` (`DOCS_SITE_THIN_FILES` 8, `DOCS_SITE_THIN_BYTES` 60000, `DOCS_SITE_MAX_PAGES` 120), `deploy/cloud.env.example`, `.env.example`, `docs/QUICKSTART.md`, `docs/SECURITY-MODEL.md` (R7)
- Test: `tests/ingest_website.rs`, `tests/ingest_git.rs`, `tests/deploy_files.rs` (the env example matches `config:check`, as `the_cloud_env_example_matches_config_check` does)

**Interfaces:** Produces: `pub fn is_thin(files: &[DocFile], config: &Ingest) -> bool` (doc files other than a root README and `is_example` paths, fewer than `thin_files` or under `thin_bytes`); `pub fn site_url(library: &Library, config: Option<&RepoConfig>) -> Option<Url>` (Decision 4: `docsUrl`, else `libraries.docs_url`, validated by `repo_config::docs_url`); `pub async fn supplement(library: &Library, version: &LibraryVersion, files: &mut Vec<DocFile>, config: Option<&RepoConfig>) -> Vec<String>` (returns warnings; adds pages as `DocFile { path: "site/<url path>.html", url: Some(page url), format: Html, .. }`). Runs only for `LibraryOrigin::Operator`, only for the default version, never for a version with `docs_folder`.

- [ ] **Step 1: Failing tests** (use the mock HTTP the existing `ingest_website.rs` uses; no network): `a_thin_repo_gets_its_site` (a git fixture with 3 doc files plus a mocked 5-page site: 5 `site/…` documents, each snippet's source is the page URL), `a_repo_with_enough_docs_is_left_alone` (no request to the site at all), `an_on_demand_library_never_crawls_a_site`, `robots_txt_disallow_means_no_pages_and_a_warning`, `a_redirect_off_the_host_is_not_followed`, `the_page_budget_stops_the_crawl` (200 mocked pages, `DOCS_SITE_MAX_PAGES=10` → 10 documents), `the_files_cap_applies_to_git_and_site_together` (a run over `INGEST_MAX_FILES` fails as `OverLimit`, as any run), `a_dead_site_is_a_warning_and_the_git_docs_stand`, `a_private_address_is_refused` (the SSRF guard; `https://localhost/` and a hostname mocked to resolve to `10.0.0.5`), `is_thin_counts_only_docs`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** Do not add a second crawler: `crawl` is the existing code with the start URL and budget passed in.
- [ ] **Step 4: Rehearse on real data, read-only.** In a scratch database of your own (Task 7's eval stack or the test DB), `library:add serde-rs/serde --docs-url https://serde.rs/ --sync`; record snippets before (the repo's 15) and after, and ask three questions through `/api/v2/context` that the repo alone cannot answer (for example "How do I rename a field when deserializing?" and "How do I write a custom Serialize implementation?"); keep the answers in `docs/m6/DOCS-SITE.md`. This is the only outward fetch; it goes to `serde.rs` once, honours robots.txt, and stops at 120 pages.
- [ ] **Step 5: Eval** `eval:run --strict` against `m6-before.json` with serde's site on and off: serde's questions improve or hold, every other library unchanged (their repos are not thin; show the count of thin corpus libraries); `RESULTS.md` row. If a corpus library other than serde is thin and its site changes an answer, show the numbers; a drop means that library's `docsUrl` is not set in the corpus (the eval pins pure-repo behaviour by default).
- [ ] **Step 6: Commit** `feat(ingest): index a docs site when a repository's own docs are thin`.

**Done when:** tests pass; serde's before/after is in `docs/m6/DOCS-SITE.md` with the three answers; strict eval exits 0; the env example and `config:check` agree.

### Task 15: The 300 libraries

**Files:**
- Create: `scripts/seed-candidates.py`, `seed/libraries.json`, `seed/EXCLUDED.md`
- Modify: `seed/README.md` (method, sources, date), `tests/seed_list.rs` (remove `#[ignore]` from `the_committed_list_is_valid`, `Expect` = 300 and Decision 1's quotas)

**Interfaces:** Consumes: Task 10's `SeedList`/`check`. Produces: `scripts/seed-candidates.py --out <dir> [--per-registry N]` (Python 3 standard library only; run as `python3 -I scripts/seed-candidates.py`): for each registry it writes `<dir>/<registry>.json` of the top `N` (default 250) packages by the registry's own popularity measure: PyPI from `https://hugovk.github.io/top-pypi-packages/top-pypi-packages.min.json` (30-day downloads); crates.io from `https://crates.io/api/v1/crates?sort=downloads&per_page=100` (paginate; send a descriptive `User-Agent` with no personal data: `context9-seed/1`); npm from the npm registry search ordered by popularity (`https://registry.npmjs.org/-/v1/search?text=boost-exact:false&popularity=1.0&size=250`) cross-checked with `https://api.npmjs.org/downloads/point/last-month/<pkg>`; Packagist from `https://packagist.org/explore/popular.json`; RubyGems from `https://rubygems.org/api/v1/downloads.json` is totals only, so use `https://rubygems.org/api/v1/search.json?query=&page=N` ordered by downloads where available, else the `bestgems.org` ranking JSON, whichever answers; Go from `https://pkg.go.dev/` imported-by is not an API: use the `https://proxy.golang.org` index plus GitHub stars as the proxy ranking and say so; Maven from `https://search.maven.org/solrsearch/select?q=*&rows=100&sort=…` is not popularity-ranked: use GitHub stars of the repository named in the POM and say so in the README. Each source's weakness is written into `seed/README.md`, never hidden.

This task is research plus curation, so its tests are the validator's. It calls public read-only APIs only (registries, `api.github.com` with `GITHUB_TOKEN=$(gh auth token)` read as an environment value for the process and never written to a file or a log).

- [ ] **Step 1: Run the generator** into `/tmp/context9-m6-seed/candidates/`; if a source fails after two tries, record it in `seed/README.md` and fill that registry's quota from the next-best source named there.
- [ ] **Step 2: Map and filter** (a second mode of the script, `--resolve`): each candidate → its repository through the registry's own metadata (`ondemand::registry` shows which field each registry uses), GitHub metadata (stars ≥ 1000, not archived, not a fork, licence key, `homepage`), doc-file count by `git ls-tree` on a shallow clone **only for the final shortlist** (≈ 450), docs URL = the registry or GitHub homepage when it is not the repository itself and passes `repo_config::docs_url`. Output the shortlist ranked per Decision 1.
- [ ] **Step 3: Curate by reading.** Open the shortlist; remove what Decision 1 excludes and anything that is not a library developers ask coding questions about; record each removal with its reason in `seed/EXCLUDED.md` (a table: package, registry, reason). Fill quotas from the next candidates. Sanity check by hand: the list contains well-known entries of each ecosystem (for example react, express, zod, lodash, django, requests, serde, tokio, laravel/framework, spring-boot, gin, rails) or `EXCLUDED.md` says why one is absent.
- [ ] **Step 4: Write `seed/libraries.json`** (300 entries, priority order: interleave ecosystems by rank so any prefix is balanced; the order is what `library:seed` follows when the cap stops it short). Remove the `#[ignore]`.
- [ ] **Step 5: Run** `cargo test --test seed_list` → PASS (300 entries, quotas, no duplicates, every licence known).
- [ ] **Step 6: Commit** `feat(seed): the 300-library seed list, with its sources and exclusions`.

**Done when:** the validator passes on the real file; `seed/README.md` gives the date, each source's URL, its weakness, and the rule for the next regeneration; `EXCLUDED.md` is non-empty.

### Task 16: `library:seed`, resumable and throttled

**Files:**
- Create: `src/console/seed.rs`, `src/config/seed.rs` (`SEED_RESERVE` default 40, `SEED_MAX_INFLIGHT` default 2, `SEED_FILE` default `seed/libraries.json`), `tests/seed_command.rs`
- Modify: `src/console/mod.rs`, `src/config/mod.rs`, `deploy/cloud.env.example` (commented, documented), `docs/QUICKSTART.md`, `docs/ops/RUNBOOK.md` ("Seeding")

**Interfaces:** Consumes: `seed::list::{parse, check}` (Task 10), `register::register(kind, target, git_ref, url)`, `ingest::host::find`, `license::known`, `Library::counted()`, the workflow starter `index(IndexLibraryVersion::new(version.id), …)` used by `library:add`, Task 9's `docs_url`. Produces:
```
library:seed [--file seed/libraries.json] [--limit N] [--reserve N] [--max-inflight N] [--dry-run] [--retry-failed] [--sample N] [--report]
```
Behaviour, in this order for each entry in list order:
1. already a library (any state but disallowed) → `skipped (exists)`; a `Disallowed` or taken-down repository → `skipped (withdrawn)`, never added;
2. `Library::counted() >= LIBRARY_CAP - reserve` (a cap of 0 means none) → stop, print `stopped at the cap: N added, M waiting`;
3. `host::find` metadata: not found/private/archived → `failed (reason)`; licence not `license::known` → `failed (licence …)`; the call itself failing (rate limit, 5xx) → `deferred`, retried on the next run, not recorded as failed;
4. `register` as `Operator` with `docs_url`, queue its default run on the `indexing` queue;
5. while the number of seeded libraries whose default version is `queued` or `indexing` is `>= max_inflight`, sleep 15 s and re-count (so the queue never holds more than `max_inflight` of the seeder's runs and the operator's own work is never behind more than that);
6. a run that ends in `error` is listed with its `error` text; it is retried only with `--retry-failed`.
`--dry-run` does steps 1–2 and 3's reads only and prints what would happen. `--sample N` takes N entries spread evenly through the list (for rehearsal). `--report` prints, for every list entry, one line: `served | indexing | queued | failed: <reason> | waiting | withdrawn`, snippet counts, `fallback` flag, and a summary of failures and **thin** libraries (fewer than 10 snippets, or `fallback = true`). Exit code 0 unless the list is invalid or the database fails; failures are data, not errors. State is the database: no file, so interruption and re-running are safe.

- [ ] **Step 1: Failing tests** (`tests/seed_command.rs`; the host API and the registries are faked with the framework's `http::fake` as `ondemand_*` tests do; indexing is queued, not run): `a_dry_run_changes_nothing`, `entries_register_in_list_order_as_operator_libraries`, `a_second_run_adds_nothing` (idempotent), `an_interrupted_run_resumes` (seed with `--limit 3`, then again: entries 4… continue), `it_stops_at_cap_minus_reserve_and_says_how_many_wait` (`LIBRARY_CAP=10`, reserve 4 → 6 added), `reserve_zero_fills_the_cap`, `a_disallowed_library_is_never_added`, `a_taken_down_repository_is_never_added`, `a_licence_not_indexed_is_failed_with_the_reason`, `a_github_rate_limit_defers_rather_than_fails`, `the_queue_never_holds_more_than_max_inflight` (fake the clock/sleep through a seam `Throttle::wait(&self)`; assert the count seen before each registration), `failed_runs_are_listed_and_retried_only_on_request`, `report_lists_thin_libraries`, `sample_spreads_evenly`.
- [ ] **Step 2: Run** `cargo test --test seed_command` → FAIL.
- [ ] **Step 3: Implement.** Keep one function per numbered step; no new abstraction beyond a `Throttle` seam for the sleep.
- [ ] **Step 4: Run** → PASS. **Step 5: Commit** `feat(seed): library:seed, resumable and capped`.

**Done when:** 13 tests pass; `deploy/cloud.env.example` still matches `config:check`; RUNBOOK's "Seeding" section has the exact production command for the owner (`context9-server library:seed --dry-run` first) and says plainly it is not run by the implementer.

### Task 17: Seed list integrity against reality (no seeding)

**Files:**
- Create: `src/console/seed.rs` (`seed:check` command in the same file), tests added to `tests/seed_command.rs`

**Interfaces:** Produces: `seed:check [--file]`: for each entry, asks the host API (read-only, throttled to 1 call per 0.3 s, `GITHUB_TOKEN` required, otherwise refuses with "set GITHUB_TOKEN") whether the repository still exists, is public and not archived, still has the licence recorded, and still has stars ≥ 1000; prints a table of changes and exits 1 if any entry is stale. It writes nothing to the database.

Why: the list ages; the owner runs this before seeding production so a renamed or relicensed repository is caught at the list, not at the run.

- [ ] **Step 1: Failing tests:** `check_finds_a_renamed_repository` (fake 301 to a new name → reported with the new name), `check_finds_a_changed_licence`, `check_finds_an_archived_repository`, `check_writes_nothing`, `check_needs_a_token`.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** **Step 4: Run** → PASS.
- [ ] **Step 5: Run it for real once**, read-only, against the committed list with `GITHUB_TOKEN=$(gh auth token)`; fix the list for every stale entry (re-run Task 15's validator) and put the output in `docs/m6/SEED-REHEARSAL.md`.
- [ ] **Step 6: Commit** `feat(seed): seed:check finds stale entries`.

**Done when:** the real run reports 0 stale entries after the list's fixes.

### Task 18: Local seeding rehearsal and quality report

**Files:**
- Create: `docs/m6/SEED-REHEARSAL.md`, `scripts/seed-rehearsal.sh`

**Interfaces:** Consumes: Tasks 9 to 17, the eval stack's Ollama (nomic, 768) from Task 7 or the hosted profile if the owner's key is already in your environment (do not use it: it is production's; use nomic).

The script starts an own Postgres (`context9-m6-seed-pg`, 55494) and Ollama (`context9-m6-seed-ollama`, 55495) under `/tmp/context9-m6-seed/`, runs the migrations, starts one `indexing` worker, and runs, with `LIBRARY_CAP=30 SEED_RESERVE=5 SEED_MAX_INFLIGHT=2`:

1. `library:seed --dry-run --sample 30` (read the plan);
2. `library:seed --sample 30` and wait for the queue to drain; kill the worker half-way once and start it again (`workflow:recover` is the scheduler's job; run it by hand), then run `library:seed` again: **no duplicate, no re-index of a served library**;
3. `library:seed --report`.

- [ ] **Step 1: Run** the script. Expected: 25 libraries added (30 − 5 reserve), the rest `waiting`; the cap stop printed; throughput in snippets a second, mean snippets and bytes per library, failures with reasons, thin libraries.
- [ ] **Step 2: Write** `docs/m6/SEED-REHEARSAL.md`: the sample (which 30 and why they are representative: one per ecosystem quota share), each command with its output, the interrupted-run evidence, the numbers above, **extrapolated** to 300 with the arithmetic shown (time at the hosted 23.5 snippets/s and at the sample's CPU rate; OpenRouter spend = tokens × $0.01 per million; disk at 11.2 KB a snippet) and **marked as extrapolated**, and the quality report's failure classes with the fix for each class (a seed-list fix, a `context9.json` the owner lacks, a cap). Fix in the list any entry whose failure is the list's fault (Task 15's validator after each change).
- [ ] **Step 3: Check the hosted-mean assumption.** If the sample's mean snippets per library differs from COSTS.md's 1,058 by more than 25 %, say so; Task 21 uses the sample's.
- [ ] **Step 4: Clean up** the containers and data (`docker rm -f` the two, delete the directory) and list what was deleted and kept.
- [ ] **Step 5: Commit** `docs(m6): the seeding rehearsal on a 30-library sample`.

**Done when:** the document shows an idempotent second run, the cap stop, the kill-and-recover run, and a failures table; nothing was seeded anywhere but the scratch database.

### Task 19: Release workflow, notes and checks

**Files:**
- Create: `.github/workflows/release.yml`, `scripts/release-notes.sh`, `scripts/release-check.sh`, `tests/release_files.rs`
- Modify: `docs/ops/BUILD.md` (a line on release builds)

**Interfaces:** Produces:
- `scripts/release-check.sh <tag>`: exit 0 and print `ok v0.1.0` when `<tag>` is `v` + the `version` of `Cargo.toml` and every `crates/*/Cargo.toml` shares it, the tree is clean, `HEAD` is on `main` (skippable with `RELEASE_ALLOW_BRANCH=1` for the rehearsal), the tag does not exist yet, and `docs/ops/GO-LIVE.md`'s migration count equals the number of files in `database/migrations`; otherwise prints one line starting `STOP:` naming the first failure and exits 1.
- `scripts/release-notes.sh <previous-tag-or-empty> <tag>`: prints Markdown: a heading `## <tag>`, sections `Features`, `Fixes`, `Docs`, `Other` from conventional-commit subjects between the tags (all of history when the previous is empty), each line `- <subject> (<short sha>)`, a final `Full list: …` line without a URL host it cannot know (uses `git config remote.origin.url` only if present). Commit text is data: it is printed with `printf '%s\n'`, never `eval`'d or interpolated into a command.
- `.github/workflows/release.yml`: triggers `push: tags: ['v*']` and `workflow_dispatch` with input `dry_run` (boolean, default `true`). Jobs: `verify` (runs `scripts/release-check.sh`, `fmt`, `clippy`, `cargo test --workspace` with the pgvector service, `npm run types:check`, `npm run check`, `npm run build`); `build` (matrix `x86_64-unknown-linux-gnu` on `ubuntu-latest`, `aarch64-unknown-linux-gnu` on `ubuntu-24.04-arm`, `aarch64-apple-darwin` on `macos-latest`; `cargo build --release --locked -p context9 -p context9-cli` binaries `context9-server` and `context9`; a tarball `context9-<tag>-<target>.tar.gz` with the two binaries, `public/`, `resources/views/`, `LICENSE`, `README.md`, `.env.example`; a `.sha256` file); `release` (needs both; `permissions: contents: write` on this job only; downloads the artifacts, concatenates `SHA256SUMS`, runs `scripts/release-notes.sh`, then `gh release create "$TAG" --draft --verify-tag --notes-file notes.md <files>` **only when `github.event_name == 'push'`**; on `workflow_dispatch` it uploads the artifacts and the notes to the run and stops). Default `permissions: contents: read`; actions pinned to the same major versions `ci.yml` uses; no secrets other than `GITHUB_TOKEN`; `concurrency` per tag.

- [ ] **Step 1: Failing tests** (`tests/release_files.rs`): workflow-as-text assertions `release_is_always_a_draft` (`--draft` present, `--latest`/`--prerelease=false` absent, no `gh release edit`, no `publish`), `release_job_alone_can_write` (only one `contents: write`), `dispatch_defaults_to_a_dry_run`, `no_secret_but_the_github_token`, `the_matrix_names_three_targets`; script tests on a temporary git repository built in the test (use `tempfile`, already a dev-dependency or add it under `[dev-dependencies]` only if absent): `notes_group_by_type`, `notes_never_execute_a_subject` (a commit subject `` fix: `touch /tmp/pwned` $(touch /tmp/pwned) `` leaves no file and appears verbatim), `an_empty_range_prints_a_heading_and_says_so`, `check_rejects_a_tag_that_does_not_match_cargo` (`STOP:` first line, exit 1), `check_rejects_a_dirty_tree`, `check_rejects_an_existing_tag`, `check_accepts_a_good_state`.
- [ ] **Step 2: Run** `cargo test --test release_files` → FAIL.
- [ ] **Step 3: Implement.** `actionlint .github/workflows/release.yml` must print nothing.
- [ ] **Step 4: Run** → PASS. **Step 5: Commit** `feat(release): a draft-only release workflow with notes and checks`.

**Done when:** the tests pass and `actionlint` is silent; no path in the workflow can create a published release.

### Task 20: `docs/RELEASING.md` and the rehearsal

**Files:**
- Create: `docs/RELEASING.md`, `docs/m6/RELEASE-REHEARSAL.md`, `scripts/release-rehearsal.sh`
- Test: `tests/release_files.rs` (`releasing_md_steps_are_runnable`)

**Interfaces:** `docs/RELEASING.md` is a numbered checklist for a Haiku-class worker. Each step has exactly: **Run** (one command in a fence), **Expect** (the exact output line or exit code), **If different** (always: `STOP. Do not retry or fix. Send the Sonnet hand-off below.`). Steps: 1 choose the version and tag (`v` + the Cargo version; a human states it); 2 `git fetch origin && git status -sb` clean and on `main`; 3 `scripts/release-check.sh <tag>` prints `ok <tag>`; 4 `scripts/release-notes.sh <prev> <tag> > /tmp/context9-release/notes.md` and read it (checks: non-empty, no line longer than 300 characters, contains `## <tag>`); 5 **dry run on GitHub**: `gh workflow run release.yml -f dry_run=true --ref main`, then `gh run watch` → conclusion `success`, the artifacts list shows three tarballs and `SHA256SUMS`; 6 download them and `shasum -a 256 -c SHA256SUMS`; run `./context9-server list` from the macOS tarball; 7 **hand-off to the owner**: print the notes and the artifact list and stop, with the sentence "Publishing is the owner's go: say `release it`." Only after the owner's words: 8 `git tag -a <tag> -m <tag>` and `git push origin <tag>` (this is the only push in the document; it is marked **OWNER GO REQUIRED**), 9 `gh run watch` for the tag run, 10 `gh release view <tag> --json isDraft` → `"isDraft": true`, 11 the owner presses Publish (never the worker), 12 verify `gh release view <tag> --json isDraft,assets` after. The hand-off template (fixed fields: step number, command, full output, `git status`, `git log -3`, what was not done) sits at the end.

- [ ] **Step 1: Failing test** `releasing_md_steps_are_runnable`: every numbered step has the three labels; every command in a **Run** fence that starts with `scripts/` names a script that exists and is executable; step 8 is the only one containing `git push` and carries `OWNER GO REQUIRED`; the word `publish` never appears in a command; the hand-off template has the six fields.
- [ ] **Step 2: Run** → FAIL. **Step 3: Write** the document.
- [ ] **Step 4: Rehearse** with `scripts/release-rehearsal.sh`, which: clones the repository to `/tmp/context9-m6-release/work`, creates a bare `origin` beside it, branches `release-rehearsal` from `m6-launch`'s HEAD, sets `RELEASE_ALLOW_BRANCH=1`, runs steps 2 to 4 for tag `v0.1.0-rehearsal` for real, runs the workflow's `verify` and `build` steps' commands locally for the host target (`cargo build --release --locked`, the tarball and checksum), checks the tarball, runs steps 8 to 10 against the **local bare origin** only (a local `git push` to a path), and proves the draft logic by running the `gh release create` line with `gh` replaced by a stub that records its arguments (`--draft` present). Also run it once with a deliberately wrong tag and once with a dirty tree and record the `STOP:` lines, then the hand-off template filled in as a Haiku worker would. `gh` is never called against github.com.
- [ ] **Step 5: Write** `docs/m6/RELEASE-REHEARSAL.md` with each command and its output, and the line "nothing published, nothing pushed to GitHub". Delete the scratch directory; list what was deleted.
- [ ] **Step 6: Commit** `docs(release): RELEASING.md and the rehearsal`.

**Done when:** the test passes and the rehearsal document shows both STOP cases and the stubbed draft call.

### Task 21: Capacity and cost with the seed list

**Files:**
- Modify: `docs/COSTS.md` (a section "The seeded launch corpus"), `docs/PLAN.md` §5 table (Launch row), `docs/ops/GO-LIVE.md` (values: `LIBRARY_CAP`)

**Interfaces:** Consumes: Task 18's measured mean snippets and bytes, Task 14's site pages per library.

- [ ] **Step 1: Compute** from the sample (not from COSTS.md's 1,058): snippets for 260 and for 300 seeds, disk (11.2 KB a snippet at 1024 dimensions, from COSTS), the memory bound against the 4 GB of 1 CU, the hosted indexing time (23.5 snippets/s) and OpenRouter spend (130 tokens a snippet, $0.01 per million), the added tokens of docs-site pages, and the headroom the reserve leaves for on-demand. Show every multiplication. Mark every figure measured or assumed.
- [ ] **Step 2: State the recommendation** the owner decides from: (a) seed 260, `LIBRARY_CAP=300`, 40 slots for community; or (b) seed 300, `LIBRARY_CAP=340`; with the memory arithmetic of each and the point at which Postgres should be raised or Growth bought.
- [ ] **Step 3: Test** `tests/ledger.rs`-style: a test `costs_md_shows_the_seed_arithmetic` asserting the section exists and contains both options (cheap guard against a lost section).
- [ ] **Step 4: Commit** `docs(costs): the seeded corpus, measured on a sample`.

**Done when:** every figure in the section is traceable to a row of `SEED-REHEARSAL.md` or a cited COSTS figure.

### Task 22: LICENSE, README, client guides, policies and templates

**Files:**
- Move: `LICENSE.md` → `LICENSE` (`git mv`; fix references in `README.md`, `Cargo.toml` `license-file` if present, docs)
- Create: `docs/CLIENTS.md`, `public/llms.txt`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `.github/ISSUE_TEMPLATE/{bug_report.yml,feature_request.yml,library_request.yml,config.yml}`, `.github/PULL_REQUEST_TEMPLATE.md`
- Modify: `README.md` (rewrite for users), `docs/QUICKSTART.md` (self-host quickstart at its top; alerts webhook marked optional in "Hosting" and RUNBOOK), `docs/SECURITY-MODEL.md` (R7), `docs/TAKEDOWN.md` (how an owner reaches us: GitHub issue form or the private advisory path)
- Test: `tests/public_docs.rs`

**Interfaces:** `README.md` has, in order: what it is (one paragraph), **Use it** (the hosted URL `https://context9.example.com`, which is live; say "free, rate-limited, no account needed to read"), connect any MCP client (HTTP and stdio snippets), the Context7-compatible API (`curl` examples for `/api/v2/libs/search` and `/api/v2/context` with real response excerpts taken from the live site by one unauthenticated `GET` each), add a library (on-demand and `/submit`), **Self-host in five minutes** (compose commands from QUICKSTART, tested), configuration pointers, licence, contributing, security. `docs/CLIENTS.md`: one section per client (Claude Code, Cursor, VS Code, Codex, Gemini CLI, and "any MCP client"), each with the exact config for the HTTP URL and for the stdio binary, **taken from the client's current docs** (look each up with the Context7 tools), and a line "Tested: <how, date>" only for those you ran (Claude Code's `claude mcp add --transport http` and the stdio binary can be run here; Context7's own client 4.9.19 was tested on production on 2026-12-25 per the first-boot report); the others say "configuration per the vendor's documentation of <date>; not run here". `SECURITY.md`: supported versions (latest release), report privately through GitHub's "Report a vulnerability" (private vulnerability reporting, enabled by the owner at go-public, Task 27), what to include, the response targets (acknowledge in 7 days), and "no public issue for a vulnerability". `CODE_OF_CONDUCT.md`: Contributor Covenant 2.1 text with attribution, enforcement contact = the same private advisory path until the owner names a mailbox (a placeholder is not allowed in the file: the sentence says "report privately as in SECURITY.md"). Templates ask only for what is needed (version, steps, expected, actual; for library requests: repository URL, licence, docs location) and say "do not paste secrets or API keys". `public/llms.txt`: a short llms.txt of the project (name, one line, links to the docs, the API, the MCP URL); `robots.txt` already allows it.

- [ ] **Step 1: Failing tests** (`tests/public_docs.rs`, text assertions): `license_is_mit_and_named_license` (`LICENSE` exists, begins `MIT License`, `LICENSE.md` absent, no doc links to `LICENSE.md`), `readme_has_the_sections_users_need` (the six headings above), `every_readme_link_resolves` (relative links point to files that exist), `security_md_has_a_private_path_and_no_email_placeholder` (contains `/security/advisories/new` or the words "Report a vulnerability", no `TODO`, no `example.com`), `code_of_conduct_credits_contributor_covenant`, `templates_exist_and_forbid_secrets`, `clients_md_marks_what_was_tested` (every client section contains a `Tested:` or `Not run here:` line), `llms_txt_links_exist`, `alerts_webhook_is_documented_as_optional` (QUICKSTART and RUNBOOK say `ALERT_WEBHOOK_URL` is optional and what is lost without it: no push notification, `/admin/status` and `alerts.yml` remain).
- [ ] **Step 2: Run** `cargo test --test public_docs` → FAIL.
- [ ] **Step 3: Write** each document. For `CLIENTS.md` run the Context7 tools for each client's current MCP configuration syntax before writing it. Run the self-host quickstart yourself on a scratch compose project (`COMPOSE_PROJECT_NAME=context9-m6-quickstart`, ports other than 8091 and 5432, data under `/tmp/context9-m6-quickstart/`) and fix the README's commands until they work as written; delete it after.
- [ ] **Step 4: Run** the tests → PASS; `actionlint` for any workflow touched. **Step 5: Commit** `docs: LICENSE, a README for users, client guides, policies and templates`.

**Done when:** the tests pass and the README's self-host commands were executed exactly as written (the transcript is in `docs/m6/SUMMARY.md`'s notes at Task 27).

### Task 23: Issue and release hygiene files for the repository itself

**Files:**
- Modify: `.github/dependabot.yml` (add `cargo` and `npm` ecosystems, weekly, `cooldown` as the existing entry), `docs/ops/GO-PUBLIC.md` is Task 27's
- Test: `tests/public_docs.rs` (`dependabot_watches_all_three_ecosystems`)

- [ ] **Step 1: Failing test**, **Step 2: run** (FAIL), **Step 3: add** the two ecosystems with `open-pull-requests-limit: 5` and grouped minor/patch updates, **Step 4: run** (PASS), **Step 5: commit** `chore(deps): dependabot for cargo and npm`.

**Done when:** the test passes and `actionlint`/YAML parse is clean.

### Task 24: The public-facing docs pass

**Files:**
- Create: `scripts/public-scan.sh`, `tests/public_tree.rs`, `scripts/public-scan.allow` (explicit, one line per allowance with its reason)
- Modify: every tracked file that matches (found by the scan): `docs/DEMO.md` (remove or fold into QUICKSTART as "Try it locally" with no demo-stack notes), `docs/COSTS.md`, `docs/CONTRACT.md`, `docs/PLAN.md`, `docs/m5/REHEARSAL.md`, `docs/ops/BUILD.md`, `docs/eval/README.md`, `docs/superpowers/plans/*.md`, `deploy/rehearse.sh`, `deploy/hostile.sh`, `scripts/*.sh`

**Interfaces:** `scripts/public-scan.sh [--tree|--diff]` prints `path:line: <match>` for every tracked file's line matching: `/Users/`, `/Volumes/`, `/private/tmp`, `~/\.claude`, `127\.0\.0\.1:8091`, `localhost:8091`, `worktree`, `examplecorp`, `ryanchan`, `agent-tool`, `\.env\.production` as a *path in prose about this machine*, `T9`, `demo stack`, `Taiwan|TWD`, and the email regex; exits 1 if any line is not in `scripts/public-scan.allow`. Scripts that legitimately default to a scratch path (`scripts/eval-stack.sh`, `deploy/rehearse.sh`) change the default to `${SCRATCH:-${TMPDIR:-/tmp}}/context9-…` (so on this machine the owner sets `SCRATCH=/tmp` in the shell; the repo's own rule that scratch goes to the T9 drive is in `AGENTS.md`-free machine config, not the repo).

This plan and the other tracked plans are in the scanned tree and name these patterns on purpose: the scrub rewrites them too (`/tmp` becomes `$SCRATCH`, the other workspace and the work address become "the other workspace" and "the work address"), and the scan's own pattern list lives only in `scripts/public-scan.sh`, which `scripts/public-scan.allow` excludes by path.

- [ ] **Step 1: Failing test** `tests/public_tree.rs`: `the_tree_has_nothing_internal` runs the script over `git ls-files` and asserts exit 0 with an empty output; `the_scan_catches_each_form` (a temp git repository holding one line per pattern, each reported); `the_allowlist_is_small_and_explained` (every allow line has a reason after `#`, at most 15 lines).
- [ ] **Step 2: Run** `scripts/public-scan.sh --tree | wc -l` (expect hundreds) and the test → FAIL.
- [ ] **Step 3: Scrub.** Mechanical replacements: `/tmp/` → `$SCRATCH/` in docs and plans; remove sentences about the demo stack on 8091 and the worktree workspace; `docs/DEMO.md` per above; shell defaults as described; keep meaning, never edit a measured number. Re-run the scripts that changed with `bash -n` and, for `deploy/rehearse.sh` and `scripts/eval-stack.sh`, a `--help`/dry invocation. `docs/eval/*.md` and `docs/m5/*.md` keep their evidence.
- [ ] **Step 4: Run** the test → PASS; `cargo test --workspace` (some tests read docs, e.g. `tests/ledger.rs`, `tests/deploy_files.rs`) → PASS.
- [ ] **Step 5: Commit** `docs: remove what is internal from the public tree` with the count of lines changed.

**Done when:** `scripts/public-scan.sh --tree` is silent and the guard test is in CI's `cargo test`.

### Task 25: Full-history secret scan and author check

**Files:**
- Create: `.gitleaks.toml`, `scripts/history-scan.sh`, `docs/m6/HISTORY-SCAN.md`
- Test: `tests/public_tree.rs` (`history_scan_script_exits_nonzero_on_a_planted_secret`, run on a temporary repository)

**Interfaces:** `scripts/history-scan.sh [--repo <path>] [--out <dir>]` clones the repository to a scratch directory (`--no-hardlinks`, never scans the working copy in place), runs `gitleaks git --redact --report-format json --report-path <out>/gitleaks.json --config .gitleaks.toml`, then prints the author table (`git log --format='%an <%ae>' | sort | uniq -c`), the committer table, any commit message or tracked file matching the public-scan patterns **in history** (`git log -p -S`/`git grep` over `git rev-list --all`, reported, not failed), and exit 1 on a gitleaks finding not allowlisted.

- [ ] **Step 1: Failing test:** build a temporary repository whose history contains an added-then-deleted `AKIA…` style key and a high-entropy `ctx9sk-` shaped token (use a documented gitleaks test token pattern, built at runtime from parts so the test file itself holds none); the script exits 1 and the report names the commit; on a clean repository it exits 0.
- [ ] **Step 2: Run** → FAIL. **Step 3: Implement.** `.gitleaks.toml` extends the default rules, adds a rule for `ctx9sk-[A-Za-z0-9_-]{43}` and for the Cloud and OpenRouter key shapes (`sk-or-v1-[a-f0-9]{64}`), and an allowlist **by path and commit-independent regex** for the fixtures the M5 review found (`tests/**` files shaped like secrets), each with a `description`.
- [ ] **Step 4: Run it on the real history** (220 commits): every finding is either a fixture (allowlisted with a reason, narrowest form) or **a real secret**, which stops the task: write the finding (commit, file, rule, never the value) into `docs/m6/HISTORY-SCAN.md` and an escalation to the coordinator naming it; do not rewrite history.
- [ ] **Step 5: Author check.** `docs/m6/HISTORY-SCAN.md` lists every author and committer identity with counts: today `ryanchan.tc@gmail.com` (204) and `ryanchan.tc@gmail.com` (16, an employer's address). Present the owner's options without choosing: leave as is; `.mailmap` (changes how `git shortlog` shows it, **not** the raw history); `git filter-repo --mailmap` rewrite (changes every commit id, needs the repository to be re-created before it goes public). Record the effect of each, and the checks the owner runs after a rewrite (re-run this script; `cargo test`).
- [ ] **Step 6: Commit** `chore(security): gitleaks config, history scan script and the author check`.

**Done when:** the scan is clean or every finding is a documented fixture; the document lists identities and the three options.

### Task 26: Dependency audit

**Files:**
- Create: `deny.toml`, `docs/m6/AUDIT.md`
- Modify: `.github/workflows/ci.yml` (job `audit`: `cargo deny check` via `EmbarkStudios/cargo-deny-action@<pinned major>` and `cargo audit` via `rustsec/audit-check@<pinned major>`; `continue-on-error: false`), `docs/RELEASING.md` (verify list mentions it)
- Test: `tests/deploy_files.rs` (`ci_runs_the_audit`)

**Interfaces:** `deny.toml`: `[licenses] allow` the SPDX list the dependency graph actually needs (generated: run `cargo deny list` and allow exactly what it shows, each reviewed: MIT, Apache-2.0, BSD-2/3-Clause, ISC, Unicode-3.0, Zlib, MPL-2.0 if present, CC0-1.0; nothing copyleft such as GPL/AGPL; an `exceptions` entry names crate and reason); `[bans] multiple-versions = "warn"`; `[advisories] yanked = "deny"`, `ignore = []` or each ignored advisory with a reason and a revisit date; `[sources] unknown-registry = "deny", unknown-git = "deny"`.

- [ ] **Step 1: Failing test** `ci_runs_the_audit` (text assertions on `ci.yml`). **Step 2: Run** → FAIL.
- [ ] **Step 3: Install the tools off the internal disk** `cargo install --locked --root /tmp/context9-m6-tools cargo-deny cargo-audit` with `CARGO_TARGET_DIR=/tmp/context9-m6-tools-target`; run `cargo deny check` and `cargo audit`. Each advisory: upgrade if a compatible release exists (`cargo update -p <crate>`; tests must pass), else ignore it in `deny.toml` with the advisory id, why it does not apply, and a revisit date; each licence problem: document. Never edit `Cargo.lock` beyond what `cargo update -p` does.
- [ ] **Step 4: Write** `docs/m6/AUDIT.md`: tool versions, the commands, the output summaries, each decision. **Step 5: Run** the test and `cargo test --workspace` → PASS.
- [ ] **Step 6: Commit** `chore(deps): cargo-deny and cargo-audit, clean or explained`.

**Done when:** both tools exit 0 locally with every ignore explained; CI runs them.

### Funding tasks F1 to F5 (added by the owner's approval; run after Task 26, before Task 27)

Shared data: `funding/ledger.json` (the operator edits it monthly: `updated` month, `monthlyCost` lines each `{item, usd, basis}` for Laravel Cloud, Postgres, OpenRouter and R2, `receivedMonthlyUsd`, `libraryCap`, and `capOptions` each `{libraryCap, monthlyUsd, note}`) and `funding/sponsors.json` (`{"sponsors": [{name, tier, url?, logo?}]}`, empty today). Both are compiled in with `include_str!` and parsed by one module, `src/funding.rs`; an edit is a commit and a deploy. No live billing API. Costs come from `docs/COSTS.md` (and Task 21's section); never invent a figure.

#### Task F1: FUNDING.yml and funding.json

**Files:** Create `.github/FUNDING.yml` (`github: riseno`), `funding.json` (repo root, fundingjson.org schema v1: read the current schema at https://fundingjson.org before writing), `funding/ledger.json`, `tests/funding.rs`.

- [ ] Failing tests: `funding_yml_names_riseno`; `funding_json_is_a_manifest` (parses; has `version`, `entity`, `projects`, `funding.channels`, `funding.plans`); `funding_json_states_the_monthly_cost` (a monthly plan's amount equals the sum of `funding/ledger.json`'s cost lines, currency USD). Implement, commit `feat(funding): FUNDING.yml and funding.json`.
- Where the schema requires an email or a person's name, do not use anyone's personal details: use the organisation name `riseno` and `replace-me@example.invalid`, which GO-PUBLIC.md (Task 27) lists as an owner TODO, as it lists enrolling `riseno` in GitHub Sponsors. Add an explicit allow line in `scripts/public-scan.allow` if the scan flags it.

**Done when:** the three tests pass and the manifest validates against the schema (record how in the report).

#### Task F2: the `/funding` page

**Files:** Create `src/funding.rs`, `resources/js/pages/Funding.tsx`; Modify `src/lib.rs`, `src/routes/web.rs`, `src/http/handlers/` (a `show` beside the About page, following the siblings), `resources/js/layouts/Site.tsx` (footer link), `README.md` (link), `tests/funding.rs`, `funding/ledger.json`, `docs/ops/RUNBOOK.md` ("Monthly: edit funding/ledger.json").

- The page shows the monthly cost by line item (Laravel Cloud, Postgres, OpenRouter, R2) with its total, funding received, the gap (`max(0, total - received)`), and what raising the library cap would cost (from `capOptions`), with the month the figures are for. Throttled like the other pages (`pages::throttle_pages`), with a `Head` title and description.
- [ ] Failing tests: the route answers 200 with the Inertia component `Funding` and props equal to the ledger file; the total and gap are computed, not stored; a received amount above the cost gives gap 0 (unit test on the pure function); the footer and README link to `/funding`.

**Done when:** tests, `npm run types:check && npm run check && npm run build` pass.

#### Task F3: the `/sponsors` page and the neutrality rule

**Files:** Create `funding/sponsors.json`, `resources/js/pages/Sponsors.tsx`; Modify `src/funding.rs`, `src/routes/web.rs`, handlers, `Site.tsx` (footer link), `README.md`, `tests/funding.rs`.

- Tiers, monthly: $5 thank you; $25 supporter, name listed; $100 backer, name and logo; $500 sponsor, name, logo and link. The page lists sponsors from the data file (a logo only at $100 and above, a link only at $500; a `url` must be `https`; a logo is a path under `public/sponsors/`, so the CSP needs no new origin), and says so plainly when there are none.
- The neutrality rule, in plain words on the page: sponsorship buys acknowledgement only, never ranking, priority, limits or features. If money runs short, the service lowers its caps; it never charges.
- [ ] Failing tests: the page's props carry tiers, sponsors and the rule; a logo or link below its tier is dropped; `ranking_code_reads_nothing_from_sponsor_data` (no `.rs` file under `src/` or `crates/` other than `src/funding.rs`, `src/lib.rs` and the two page handlers mentions `funding` or `sponsor`, case-insensitive; and the test fails if the scan visits no file under `src/retrieval/` or `crates/context9-core/`).

**Done when:** tests and the npm checks pass.

#### Task F4: public usage numbers

**Files:** Modify `src/funding.rs` or the page handler, `Funding.tsx`, `tests/funding.rs`.

- On `/funding`: libraries indexed (the active libraries with a served version, the same count the home page shows), queries a day (the mean over the last 7 complete days, from the existing `query_stats` table; a day with no row counts 0), and libraries requested (read the schema to pick the existing record of requests; say in the report which and why). Aggregates only: no per-user, per-network, per-library or per-query value. Cached with `cache::remember` for 1 hour.
- [ ] Failing tests: the three numbers on seeded fixtures; today's partial day and days older than 7 are excluded; the props hold only the three integers; a second request within the TTL reads the cache.

**Done when:** tests and the npm checks pass.

#### Task F5: the pitch

**Files:** Create `docs/funding/PITCH.md`; Test: `tests/funding.rs` (`the_pitch_leaves_the_real_numbers_to_the_owner`: contains `{{LIBRARIES}}`, `{{QUERIES_PER_DAY}}`, `{{MONTHLY_ASK_USD}}`; at most 40 lines).

- Half a page, from the report's short pitch draft: free, MIT, MCP server and Context7-compatible API, no paid tier, the monthly cost, costs public at `/funding`, sponsorship buys a logo and thanks and never ranking or priority. State that Context7's free tier is 1,000 API calls a month (context7.com/plans, read 2026-12-25) and tell the owner to re-read it on the day of sending. A short comment block says where each placeholder comes from (`/funding` on production).

**Done when:** the test passes.

### Task 27: Owner go lists and close-out

**Files:**
- Create: `docs/ops/GO-PUBLIC.md`, `docs/ops/LAUNCH.md`, `docs/m6/SUMMARY.md`, `docs/m6/REVIEW-LEDGER.md`, `tests/m6_ledger.rs`
- Modify: `README.md` (status line), `docs/PLAN.md` (milestone table: M6 done, deviations), `docs/ops/GO-LIVE.md` ("9. Afterwards" points to the two new lists), `docs/eval/RESULTS.md` (final row), `eval/baseline.json` **only if** every metric is at least the old value and the owner-visible rows say so (otherwise leave it and say why), `docs/ops/RUNBOOK.md`

**Interfaces:**
- `docs/ops/LAUNCH.md` ("Performed by the owner only. Not done by the implementer."): the production steps for this milestone, in order, each with who/where/command/how to see it worked: 1 merge `m6-launch` to `main` and push (owner's go); 2 confirm the Cloud build log's first line reads Node 22 (else set Node in Cloud's environment settings); 3 deploy; `context9-server migrate --force` prints "1 migration ran."; 4 `context9-server library:adopt /django/django --sync` then ask a django question; 5 `library:reindex` for each library live today (titles, sections); 6 `context9-server seed:check` (read-only), fix stale entries by a commit; 7 **the cap decision** from Task 21 (260 seeds with `LIBRARY_CAP=300`, or `LIBRARY_CAP=340`), set and redeploy; 8 `library:seed --dry-run`, read it, then `library:seed` (it stops by itself and says how many wait; check `/admin/status` and OpenRouter's usage after the first hour; the low-balance alert is the stop signal); 9 `library:seed --report` and review thin libraries; 10 check HNSW's pgvector version in Cloud's database (`SELECT extversion FROM pg_extension WHERE extname='vector'`) against Task 6's finding; 11 optional: alerts webhook; 12 run `scripts/hostile.sh --remote …` again (check 1 now passes).
- `docs/ops/GO-PUBLIC.md` also carries the funding TODOs from Task F1: enrol `riseno` in GitHub Sponsors with the four tiers of Task F3, and replace `replace-me@example.invalid` in `funding.json`.
- `docs/ops/GO-PUBLIC.md` ("Performed by the owner only. Never executed by an agent."): 1 decide the author question (Task 25's three options); 2 re-run `scripts/history-scan.sh` and `scripts/public-scan.sh --tree` on a fresh clone: both clean; 3 read `SECURITY.md`, `CODE_OF_CONDUCT.md`, `LICENSE`; 4 repository settings **before** visibility changes: enable private vulnerability reporting, secret scanning and push protection, Dependabot alerts, branch protection on `main` (CI required), disable the wiki; 5 flip visibility (`gh repo edit riseno/context9 --visibility public --accept-visibility-change-consequences`, owner's hands); 6 first release by `docs/RELEASING.md`, dry run then real, owner presses Publish; 7 index the project's own docs (`context9-server library:add riseno/context9`); 8 announce (the owner's text, none drafted here); 9 what to watch for a week (the issue form, `/admin/queue`, OpenRouter, the Cloud bill) and what to do if a secret was found after all (rotate first, then history).
- `docs/m6/REVIEW-LEDGER.md` and `tests/m6_ledger.rs`: the same shape and test as `tests/ledger.rs`: every item from the M5 deferred list and the first-boot findings (rustfmt CI, Node 26, hostile check 1, `/admin` verbs, `TRUSTED_PROXIES`, HNSW small share, django limit, HSTS not on: the owner's step 6 of GO-LIVE is repeated in LAUNCH.md) names the commit and test that closed it, or an accepted risk.
- `docs/m6/SUMMARY.md`: what was built per task with evidence, the before/after eval table (all rows from `RESULTS.md`), the Task 5 and README quickstart transcripts, deviations from the brief (the cap reserve, the docs-site scope, the local release rehearsal), what is unverified until the owner acts, and what was deleted and kept in scratch.

- [ ] **Step 1: Failing test** `tests/m6_ledger.rs`: `every_loose_end_is_closed_or_accepted` (parses the new ledger like `tests/ledger.rs`; at least 8 rows; no empty "Fixed in", no `TODO`), `the_owner_lists_say_who_does_them` (both lists contain "Performed by the owner only" and `GO-PUBLIC.md` contains "Never executed by an agent"; no step of either appears as a command in any script under `scripts/` or `deploy/` except those the lists name as owner-run), `go_public_never_pushes_or_flips_in_a_script` (grep `scripts/` and `.github/` for `--visibility`: no match).
- [ ] **Step 2: Run** → FAIL. **Step 3: Write** the documents; run the final verification below and paste real output into `SUMMARY.md`.
- [ ] **Step 4: Final verification:** `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (passed count ≥ the baseline from Task 1, 0 failed); `npm ci && npm run types:check && npm run check && npm run build`; `scripts/eval-m6.sh` then `eval:run --strict --baseline eval/baseline.json --out eval/runs/m6-final.json` exit 0, with the final table; `actionlint`; `scripts/public-scan.sh --tree`; `scripts/history-scan.sh`; `cargo deny check`; `deploy/check-compose.sh`; `scripts/check-deploy-step.sh`.
- [ ] **Step 5: Clean up** every container, volume and directory this plan created (`context9-m6-*`), list what was deleted and what was kept (the eval report copies and the rehearsal documents are in the repository).
- [ ] **Step 6: Commit** `docs(m6): summary, owner lists and review ledger`.

**Done when:** the verification block passes and is pasted; the working tree is clean; `git log m6-launch ^origin/main` lists the plan's commits; nothing was pushed.

### Task 28: Independent review (Opus) and its fixes

Not an implementer task: the coordinator dispatches one independent **Opus** reviewer on `git diff origin/main..m6-launch` with the brief "the diff, `docs/superpowers/plans/2026-12-25-context9-m6-launch.md` and the M5 review report as the model of what a review is; read-only, verify claims by running the commands; report findings most severe first; no fixes". It checks specifically: the eval rule (re-run `eval:run --strict` itself), the exposure of the docs-site fetch, the seeder's cap and licence gates, the release workflow's draft-only property, the public scan's blind spots, and whether any step touched production or pushed. The coordinator then hands each finding to a Sonnet worker as its own small task, each with a test; the owner's go lists are re-read last.

- [ ] **Step 1:** reviewer's report saved to `/tmp/context9-m6-review-report/report.md`. **Step 2:** fixes with tests, one commit each. **Step 3:** `docs/m6/SUMMARY.md` gains a "Review fixes" table (finding, fix, test) as M5's has. **Step 4:** the full verification block of Task 27 again.

**Done when:** every finding is fixed, or listed with its reason as accepted risk in `docs/m6/REVIEW-LEDGER.md`.

---

## Self-review (run by the plan's author against the brief)

- **Spec coverage:** 1 seed corpus: Tasks 10, 15, 16, 17, 18, 21. 2 docs sites: Tasks 9, 14. 3 versioned folders: Task 13. 4 answer quality: Tasks 7, 8, 11, 12 (each with the eval rule). 5 releases: Tasks 19, 20. 6 open-sourcing readiness: Tasks 22 to 26 and the go-public list in 27. 7 loose ends: Tasks 1 (rustfmt, Node), 2 (hostile), 3 (django), 4 (`/admin`), 5 (`TRUSTED_PROXIES`), 6 (HNSW), 22 (alerts webhook optional). 8 workers and review: Task 28, and every task is sized for one Sonnet worker.
- **Interfaces** named in later tasks (`docs_url`, `docs_folder`, `SeedList`, `strict_regressions`, `clamp_budget`, `VersionedFolder`) are defined in the task that produces them (9, 10, 7, 8, 13).
- **Not decided by the plan on purpose (the owner's):** the author-address option, whether to seed 260 or raise the cap to 340, when to publish, when to go public, whether the extracted crates are ever published.

Task count: 28 (27 implementer tasks and the independent review).
