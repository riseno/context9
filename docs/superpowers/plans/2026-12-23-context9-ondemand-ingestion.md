# context9 On-demand Ingestion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Nobody adds libraries by hand. When an agent calls `resolve-library-id` or `query-docs` for a library context9 does not have, context9 finds its source, queues an index run, and answers at once with "being indexed, ask again in about N seconds"; the next call after the run finishes gets real documentation.

**Architecture:** A miss never blocks on an index. A new `src/ondemand/` module turns an unknown name (or an unknown `/org/project` ID) into a git source through package registries and GitHub search, passes it through cheap gates (negative cache, per-IP and global limits, a pending cap, host allow-list, deny list, licence pre-check), registers the library with `origin = on_demand`, and starts the existing `IndexLibraryVersion` workflow with its `index.{id}` unique key, so concurrent misses share one run. Both retrieval entry points ask `ondemand` for a status (`Pending`, `Failed`, `Rejected`, …) and render it as text the upstream MCP client shows as a normal answer (HTTP 202 on `/api/v2/context`, one extra result on `/api/v2/libs/search`). The queue worker and the scheduler become part of the standard stack, since nothing indexes without them.

**Tech Stack:** Rust 1.99 / edition 2024, `laravel-rust` 0.5 (`database-postgres`, `ai`), Postgres 17 + pgvector. No new crate dependencies (`globset`, `serde_json`, `sha2` are already in `Cargo.toml`).

**Spec:** the owner's idea and the creator's design calls in the task brief (restated under [Decisions](#decisions-this-plan-makes)); `docs/PLAN.md` (§5 abuse and submission rules, §7 decisions 2, 6, 8); `docs/CONTRACT.md` (MCP and `/api/v2` shapes this must keep); `docs/DEMO.md`; `docs/superpowers/plans/2026-12-23-context9-m3.md` (format, and the code this extends). Upstream behaviour read in `$SCRATCH/context9-ref` (commit `58bb4de`): see [Upstream client facts](#upstream-client-facts).

**Base:** branch `m3-versions-freshness` (this branch is cut from it, at `228758e`).

## Upstream client facts

Read from `packages/mcp/src/lib/api.ts` and `utils.ts`; every answer below is chosen so the unmodified `@upstash/context7-mcp` shows it as an ordinary result.

- `fetchLibraryContext` (`query-docs`): `!response.ok` becomes an error text with `isError: true`; **a 202 is `ok`**, so its plain-text body is returned as a normal success. An empty body prints a fixed "Documentation not found or not finalized…" text, so a pending answer must never be empty. The client has no special handling of a 202 for this tool (the 202 handling in `api.ts` is for the experimental code tools, whose wording we borrow: "This is not an error", `Retry-After`).
- `searchLibraries` (`resolve-library-id`): any `ok` response is parsed as `{results, searchFilterApplied}`; `state` is not read when formatting. `formatSearchResult` skips the `Code Snippets` line when `totalSnippets` is `-1`. So a pending library is just one more result whose `description` says it is being indexed and when to ask again.
- A 404/4xx/5xx shows `message` as an error. We use that only for "unknown" and "rejected" answers on `query-docs`, never for "pending".

## Global Constraints

- Rust 1.99, edition 2024; `laravel-rust = "0.5"`; the app crate's `[lib] name = "app"`.
- Laravel Rust APIs come from the docs bundled with the crate: `~/.cargo/registry/src/*/laravel-rust-0.5.0/docs/*.md`. Read the doc named in each task before coding; never guess from PHP Laravel. Docs used here: `cache.md` (Storing items: `cache::add`, `cache::put`, `cache::get`; Atomic locks), `rate-limiting.md` (Limiting your own code, Responses), `context.md` (Adding to the context), `middleware.md` (Defining middleware), `requests.md` (`ip_network`), `http-client.md` (Authentication, Timeouts, Testing), `tasks.md` (`task::try_join!`, `task::timeout`, `task::map`), `workflows.md` (Starting a run once, Faking starts), `queues.md` (Running the worker), `scheduling.md` (Running the scheduler locally, Preventing overlap), `configuration.md` (Your own configuration sections), `migrations.md`, `schema.md`, `testing.md`.
- Follow `AGENTS.md` and the skills under `.agents/skills/` for the area you touch. Lean handlers, domain names, comments only for a non-obvious why, `ponytail:` comments for deliberate corner-cuts that name the ceiling.
- No new crate dependency. Registry JSON is read with `serde_json::Value`; Maven's POM is scanned as text (Task 5).
- Database: `docker compose up -d postgres`, `export DATABASE_URL=postgres://postgres:password@127.0.0.1:5432/context9`.
- Scratch and build output on the scratch drive, **a target directory of its own for this worktree** (a shared one gives stale artifacts and ICEs): `export CARGO_TARGET_DIR=$SCRATCH/context9-ondemand-target TMPDIR=$SCRATCH`. Other scratch under `$SCRATCH/context9-ondemand-*`. Delete what you created when done and report it.
- Baseline: run `cargo test --workspace` before Task 1 and record the passed/ignored counts. A task never lowers the passed count.
- Every task ends green on `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`, then the ai-slop-cleaner pass over the files it touched.
- Untrusted input, as in M2/M3, and now also: every library name and ID an anonymous caller sends, every field of registry and GitHub search JSON, every repository URL a package author wrote into metadata. Bound every read (`net::fetch` byte caps), never panic, never log the offending content, never use the caller's text in a URL without percent-encoding or the character check of Task 3.
- All new outbound HTTP goes through `ingest::net` (`check_url` on every hop, pinned addresses, byte cap, `INGEST_HTTP_TIMEOUT_SECONDS`), except `api.github.com` with a token (Task 5), which uses the HTTP client directly because `net::fetch` cannot send a header.
- Compatibility surface keeps its shape: `resolve-library-id`, `query-docs`, `/api/v2/libs/search`, `/api/v2/context`. New: a result with `state: "initial"` and `totalSnippets: -1`; a 202 on `/api/v2/context`. No "Context7" branding in user-visible text.
- On-demand is **off by default** (`ONDEMAND_ENABLED=false`); `.env.example`, compose and the demo turn it on.
- The repo stays private/local: commit on this branch, no push, no remote.
- Out of scope: version indexing on demand (a miss on `/org/project/v2` of a known library keeps today's fallback), website crawling on demand (Decision 4), a quick README answer (Decision 5), accounts and per-key limits (M5), the moderation queue (M5).

## Decisions this plan makes

(So the implementer does not need to ask. Where it departs from the creator's design calls it says so; the reasons are in the hand-off note.)

1. **A miss is "no exact name match", not "no result".** `resolve_libraries` is a fuzzy trigram search, so it nearly always returns something. On-demand fires when no result's title or last slug segment equals the asked name after normalisation (lowercase, alphanumerics only, a trailing `js` ignored on both sides). `next` matches `Next.js`; `react` does not match `react-router`. A name that does not look like a package name (`^[A-Za-z0-9@][A-Za-z0-9._@/-]{0,99}$`, so no spaces) never triggers: agents pass sloppy phrases as `libraryName`, and a GitHub search for "react hooks tutorial" would index junk.
2. **An unknown `/org/project` ID maps straight to `github.com/org/project`** (the creator's call, kept). IDs whose first segment is `websites`, `llmstxt` or `openapi`, host-qualified IDs (`/github.com/o~n`), and IDs of a library that already has a row (any state) never trigger.
3. **Resolution runs inline, bounded; indexing never does.** Looking up registries takes 1–3 s, and the answer needs the library ID, so it runs inside the call under `ONDEMAND_RESOLVE_SECONDS` (6), after every cheap gate. The clone, parse and embed (77 s for 61 snippets on CPU) run only in the queue worker.
4. **Registry order and tie-break.** All seven registries are queried concurrently by exact name. If several answer, the repository most of them agree on wins; a tie goes to the fixed order npm, PyPI, crates.io, Packagist, RubyGems, Go, Maven. GitHub search runs only when no registry answers, and its hit must have at least `ONDEMAND_MIN_STARS_SEARCH` (100) stars and the exact repository name. The fallback to a docs site is **llms.txt only** (`https://{homepage host}/llms.txt`, kind `llmstxt`, a registry homepage only): a website crawl is a five-minute outbound crawler that any package author could aim at any host, so crawls stay operator-added.
5. **No README quick answer.** It needs a second, lexical-only retrieval path, a second "served from README" state in the contract and a second set of tests, to save a minute on a call whose real fix is "ask again". The existing fallback already indexes README and examples when a repository has no docs. Revisit only if the eval (M4) shows agents give up before the retry.
6. **Licence is enforced in the pipeline, for on-demand libraries only.** `license::detect` (the checkout's licence file) else the host's SPDX id must be one of `license::LICENSES` (all OSI-approved); otherwise the first run fails with a fatal error and the library becomes `Disallowed` (PLAN §7.2). A GitHub API pre-check saves the clone when it already shows a non-OSI or missing licence, but the API is rate-limited without a token (60/hour per server), so the pipeline check is the authority and an API failure just means "clone and look". Operator-added libraries are not changed by this plan.
7. **Failure memory.** An unresolvable name is cached (`ONDEMAND_MISS_TTL_MINUTES`, 60); a rejected one longer (`ONDEMAND_REJECT_TTL_HOURS`, 168); a failed run lives on in its library row (`library_versions.state = error`, first generation never finalized) and is retried by the next lookup after `ONDEMAND_RETRY_MINUTES` (60). `refresh::run_due` does **not** retry these (it reads `libraries.state = 'active'` only, and a library whose first run failed is still `queued`; the M3 text in QUICKSTART that says otherwise is wrong for that case, Task 13 corrects it).
8. **Operator controls.** `ONDEMAND_ENABLED`, `ONDEMAND_HOSTS` (default `github.com,gitlab.com,bitbucket.org`), `ONDEMAND_DENY` and `ONDEMAND_ALLOW` (comma-separated globs over library IDs, `globset` as `repo_config` already uses it; a non-empty allow list admits only matches), and the existing `library:remove`.
9. **Limits count what costs us.** Per client network (`request.ip_network()`, so an IPv6 `/64` is one client): `ONDEMAND_PER_IP_PER_HOUR` (10) attempts that reach step 4 of Task 8; global `ONDEMAND_GLOBAL_PER_HOUR` (60); at most `ONDEMAND_MAX_PENDING` (20) on-demand versions queued or indexing. A status lookup of a library that already has a row costs nothing, so polling is free.
10. **No separate status route.** The 202 on `/api/v2/context` (and the pending result on `/api/v2/libs/search`) is the status; a `GET /api/v2/libs/status` would repeat it.

## Review Focus

Failure modes the brief implies that no feature task would otherwise test. Each has a test in the owning task.

1. Hostile names and IDs: spaces, 5,000 characters, NUL, `../x`, `@scope/pkg`, `--upload-pack=x`, Unicode look-alikes, `/websites/x`, `/github.com/o~n`, `/org/` (Tasks 3, 8).
2. Hostile registry data: a repository URL that is `ssh://`, `git://`, `http://`, has user info, names an internal host or another host than the allow-list, is npm shorthand (`github:o/r`, `o/r`) or has a trailing `.git` or `#readme`; a 10 MB body; a registry that redirects to a private address; two registries that disagree (Tasks 4, 6).
3. Abuse: 1,000 distinct names from one network, the same bad name hammered 1,000 times, many networks hitting the global cap, the pending cap reached, a name that resolves to a repository that is already indexed under another ID (Task 8).
4. Stuck and failed states: the worker is down (a queued version nobody runs), a run failed (retry after the delay, not before), a licence rejection (never retried inside the TTL, never listed), a pending library asked by name and by ID, a pending library never outranking an exact finalized match (Tasks 8, 9, 10, 12).
5. Client compatibility: the upstream client against pending, failed, rejected and unknown answers (pending is never `isError`, never an empty body), `type=json` pending, and malformed JSON on `/mcp` still giving `-32700` after the new middleware (Tasks 10, 11, 13).

---

## File Map

```
Dockerfile, .dockerignore                         release image for server, worker, scheduler       (T1)
compose.yaml                                      profile `app`: migrate, server, worker, scheduler  (T1)
scripts/stack.sh                                  host stack: server + worker + scheduler            (T1)
scripts/demo.sh                                   uses stack.sh; adds the on-demand step             (T1, T13)
tests/stack.rs                                    worker listens to the workflow's queue             (T1)
src/config/ondemand.rs                            OnDemand section (ONDEMAND_* keys, GITHUB_TOKEN)   (T2)
database/migrations/2026_12_27_100000_add_library_origin.rs                                          (T2)
src/models/library.rs                             LibraryOrigin, Library.origin                      (T2)
src/ondemand/mod.rs                               Lookup, status, request entry points               (T7, T8)
src/ondemand/name.rs                              name normalisation, plausibility, ID mapping       (T3)
src/ondemand/policy.rs                            host allow-list, allow/deny globs                  (T3)
src/ondemand/registry.rs                          seven registries: URLs and metadata parsing        (T4, T5)
src/ondemand/source.rs                            GitHub search, llms.txt probe, resolve()           (T5, T6)
src/ondemand/status.rs                            status_of(slug), text for each state               (T7)
src/ondemand/requeue.rs                           stalled-queue sweep                                (T12)
src/ingest/pipeline.rs                            licence gate for on-demand libraries               (T9)
src/ingest/host.rs                                optional GITHUB_TOKEN, `size`                      (T5)
src/retrieval/search.rs, resolve.rs               hook points                                        (T10, T11)
src/mcp_tools.rs, src/http/handlers/{libs,context}.rs, src/http/middleware/client_network.rs        (T10, T11)
crates/context9-core/src/format.rs                skip `Code Snippets` when -1                       (T10)
tests/{stack,ondemand_config,ondemand_name,ondemand_registry,ondemand_source,ondemand_request,
       ondemand_license,ondemand_resolve,ondemand_context,ondemand_requeue}.rs
tests/fixtures/registry/*.json                    trimmed live responses                             (T4, T5)
docs/{CONTRACT,DEMO,QUICKSTART,PLAN}.md, .env.example                                                (T13)
```

Order: 1 first (everything after needs a worker to be meaningful). 2 next. 3, 4 are independent after 2. 5 needs 4. 6 needs 3, 5. 7 needs 2. 8 needs 3, 6, 7. 9 needs 2. 10 and 11 need 8. 12 needs 7. 13 needs all.

---

### Task 1: The worker and the scheduler are part of the stack

Today `scripts/demo.sh` starts only `context9-server`; a queued run (`library:add` without `--sync`, `POST /api/v2/add/repo/*`, the refresh) never executes, because nothing runs `queue:work`, and `refresh-due` never fires because nothing runs `schedule:work`. The workflow's queue is named `indexing` (`src/workflows/index_library_version.rs:32`), so a worker started with the default queue would idle too.

**Files:**
- Create: `scripts/stack.sh`, `Dockerfile`, `.dockerignore`, `tests/stack.rs`
- Modify: `compose.yaml`, `scripts/demo.sh` ("Start the server" step), `.env.example`, `docs/QUICKSTART.md`, `docs/DEMO.md`

**Interfaces:**
- Produces: `scripts/stack.sh {up|down|status}` starts/stops three host processes (`context9-server`, `queue:work`, `schedule:work`) with pid files and logs under `storage/logs/{server,worker,scheduler}.{pid,log}`; `DEMO_PORT`/`SERVER_PORT` as in the demo. Compose profile `app` with services `migrate` (one-shot), `server`, `worker`, `scheduler`, all on one image built from `Dockerfile`.
- Read before coding: `queues.md` (Running the worker: `--queue=indexing,default`, `--concurrency`), `scheduling.md` (Running the scheduler locally: `schedule:work`), `deployment.md` (queue and scheduler sections).

- [ ] **Step 1: Write the failing test** `tests/stack.rs`:
  - `worker_listens_to_the_workflow_queue`: reads `src/workflows/index_library_version.rs`, extracts the string after `queue = ` in the `#[workflow(..)]` attribute, then reads `scripts/stack.sh` and `compose.yaml` (via `env!("CARGO_MANIFEST_DIR")`) and asserts each has a line with `queue:work` and `--queue=` whose list contains that name. It names the exact bug: a worker that never drains `indexing`.
  - `scheduler_runs_in_both`: both files contain `schedule:work`.
- [ ] **Step 2: Run to see it fail:** `cargo test --test stack` → FAIL (no `scripts/stack.sh`).
- [ ] **Step 3: Implement `scripts/stack.sh`.** `up` runs the three commands detached from the built binary (`cargo metadata` target directory, as `demo.sh` does), worker as `queue:work --queue=indexing,default --concurrency=2`; skips a process whose pid file points at a live process; `down` kills the three; `status` prints which are alive.
- [ ] **Step 4: `Dockerfile`** (multi-stage: `rust:1.99-bookworm` builds `--release --bin context9-server`; `debian:bookworm-slim` runtime with `git` (2.39, above the 2.37 floor) and `ca-certificates`; default `CMD ["context9-server"]`). `compose.yaml` gains, under `profiles: ["app"]`, `migrate` (`command: migrate`, `depends_on` postgres healthy), `server` (port `${SERVER_PORT:-8000}:8000`, `/up` healthcheck), `worker` (`queue:work --queue=indexing,default --concurrency=2`), `scheduler` (`schedule:work`), each with `DATABASE_URL=postgres://postgres:password@postgres:5432/context9`, `EMBEDDINGS_URL=http://embeddings:11434/v1`, `INGEST_WORK_DIR=/var/lib/context9/ingest` on a volume, and `env_file: .env` for `APP_KEY`. Plain `docker compose up` stays Postgres + Ollama only.
- [ ] **Step 5: `scripts/demo.sh`:** replace the inline `nohup` block by `scripts/stack.sh up` and wait on `/up`; add the line "The worker and scheduler run beside the server, so queued libraries index without `--sync`" to the step's output. `.env.example` gets a comment block naming the three processes. Update the "Stop it" section of `docs/DEMO.md` to `scripts/stack.sh down`.
- [ ] **Step 6: Run:** `cargo test --test stack` → PASS. `docker compose --profile app config -q` exits 0. `bash -n scripts/stack.sh scripts/demo.sh` exits 0.
- [ ] **Step 7: Smoke (manual, recorded in the commit message):** with Postgres and Ollama up and the model pulled, `scripts/stack.sh up`, then `cargo run -- library:add pallets/itsdangerous` (no `--sync`); `library_versions.generation` becomes 1 within 3 minutes with no other command. Then `docker compose --profile app up -d --wait` on a clean data dir reaches `/up` and does the same.
- [ ] **Step 8: Commit** `feat(stack): run the queue worker and the scheduler with the server`.

**Done when:** a queued add finishes with only `scripts/stack.sh up` (or the compose profile) running, and `tests/stack.rs` fails if the worker's queue list ever stops containing `indexing`.

---

### Task 2: Configuration and the library's origin

**Files:**
- Create: `src/config/ondemand.rs`, `database/migrations/2026_12_27_100000_add_library_origin.rs`, `tests/ondemand_config.rs`
- Modify: `src/config/mod.rs`, `src/models/library.rs`, `src/models/mod.rs`, `.env.example`

**Interfaces:**
- Produces: `config::ondemand::OnDemand` (`#[derive(Clone, Section)]`, `OnDemand::current()`), fields and defaults:

  | field | env | default |
  | --- | --- | --- |
  | `enabled: bool` | `ONDEMAND_ENABLED` | `false` |
  | `hosts: Vec<String>` | `ONDEMAND_HOSTS` | `github.com,gitlab.com,bitbucket.org` |
  | `deny: Vec<String>`, `allow: Vec<String>` | `ONDEMAND_DENY`, `ONDEMAND_ALLOW` | empty |
  | `per_ip_per_hour: u64`, `global_per_hour: u64` | `ONDEMAND_PER_IP_PER_HOUR`, `ONDEMAND_GLOBAL_PER_HOUR` | `10`, `60` |
  | `max_pending: u64` | `ONDEMAND_MAX_PENDING` | `20` |
  | `eta_seconds: u64` | `ONDEMAND_ETA_SECONDS` | `90` |
  | `resolve_seconds: u64` | `ONDEMAND_RESOLVE_SECONDS` | `6` |
  | `miss_ttl_minutes: u64`, `reject_ttl_hours: u64`, `retry_minutes: u64` | `ONDEMAND_MISS_TTL_MINUTES`, `ONDEMAND_REJECT_TTL_HOURS`, `ONDEMAND_RETRY_MINUTES` | `60`, `168`, `60` |
  | `stale_minutes: u64` | `ONDEMAND_STALE_MINUTES` | `15` |
  | `min_stars_search: i64` | `ONDEMAND_MIN_STARS_SEARCH` | `100` |
  | `github_token: String` | `GITHUB_TOKEN` | empty (redacted in `Debug`, like `Ingest.admin_token`) |

- Produces: `models::LibraryOrigin { Operator, OnDemand }` (`Enum`, snake_case), `Library.origin` (`#[default]` `Operator`), migration adds `libraries.origin` string, not null, default `operator`, and an index on (`origin`, `state`).
- Read before coding: `configuration.md` (Your own configuration sections; how `Ingest` parses lists, copy its pattern or comma-split in one helper), `migrations.md`, `schema.md`, `models.md` (enum columns, as `LibraryKind`).

- [ ] **Step 1: Write the failing tests** `tests/ondemand_config.rs`: `defaults_are_conservative` (`enabled == false`, `hosts == ["github.com","gitlab.com","bitbucket.org"]`, the numbers above, `format!("{:?}", config)` does not contain a configured token); `env_overrides_lists` (`app::testing::configure().with_env("ONDEMAND_DENY", "/evil/*, /bad/x")` gives two trimmed entries); `a_new_library_is_operator_origin` (`create!(Library::factory())` has `origin == LibraryOrigin::Operator`).
- [ ] **Step 2:** `cargo test --test ondemand_config` → FAIL (compile).
- [ ] **Step 3: Implement** the section, the enum and the migration (forward-only, `up` only, like the siblings). Add every key to `.env.example` with `ONDEMAND_ENABLED=true` and a comment that the default is off.
- [ ] **Step 4:** `cargo test --test ondemand_config --test models` → PASS; `cargo run -- migrate` then `migrate:fresh` on a scratch database both succeed.
- [ ] **Step 5: Commit** `feat(ondemand): configuration and library origin`.

**Done when:** the three tests pass and `migrate:fresh` works on pgvector Postgres.

---

### Task 3: Names, IDs and policy (pure functions)

**Files:**
- Create: `src/ondemand/mod.rs` (declares the submodules; `pub mod name; pub mod policy;`), `src/ondemand/name.rs`, `src/ondemand/policy.rs`, `tests/ondemand_name.rs`
- Modify: `src/lib.rs` (`pub mod ondemand;`)

**Interfaces:**
- Produces in `name.rs`:
  - `pub fn plausible(name: &str) -> Option<&str>`: the trimmed name when it matches `^[A-Za-z0-9@][A-Za-z0-9._@/-]{0,99}$`, else `None`.
  - `pub fn normalize(name: &str) -> String`: lowercase, ASCII alphanumerics only, a trailing `js` removed (`"Next.js"` and `"nextjs"` → `"next"`; `"js"` stays `"js"`).
  - `pub fn is_match(asked: &str, title: &str, slug: &str) -> bool`: `normalize(asked)` equals `normalize(title)` or `normalize(last slug segment, after any "~")`.
  - `pub fn github_repo(id: &LibraryId) -> Option<(String, String)>`: `(owner, name)` for a `/org/project` ID whose owner is not in `register::NON_GIT_PREFIXES` and whose parts pass `register::parse_repo`; `None` for host-qualified or versionless-invalid IDs (the version part of the ID is ignored; the library is what is created).
- Produces in `policy.rs`: `pub fn host_allowed(clone_url: &str, config: &OnDemand) -> bool` (exact host match against `config.hosts`, `www.` ignored); `pub fn slug_allowed(slug: &str, config: &OnDemand) -> bool` (deny globs win, then a non-empty allow list must match; `globset`, case-insensitive).

- [ ] **Step 1: Write the failing tests** in `tests/ondemand_name.rs`:
  - `plausible` accepts `pino`, `@scope/pkg`, `Next.js`, `a`; rejects `"react hooks"`, `""`, `"   "`, a 101-character name, `"a\0b"`, `"../x"`, `"--upload-pack=x"`, `"é"`, `"-x"`.
  - `names_match`: (`"next"`, `"Next.js"`, `"/vercel/next.js"`) true; (`"react"`, `"react-router"`, `"/remix-run/react-router"`) false; (`"nextjs"`, `"Next.js"`, …) true; (`"pino"`, `"x"`, `"/github.com/pinojs~pino"`) true.
  - `github_repo`: `/pinojs/pino` → `Some(("pinojs","pino"))`; `/pinojs/pino/v9` → same; `/websites/foo`, `/llmstxt/x`, `/openapi/x`, `/github.com/a~b` → `None`; `/a/--x` → `None`.
  - `slug_allowed`: with `ONDEMAND_DENY=/evil/*` `/evil/x` false, `/good/x` true; with `ONDEMAND_ALLOW=/pallets/*` only `/pallets/*` true; deny beats allow.
  - `host_allowed`: `https://github.com/o/r` true; `https://evil.test/o/r` false; `https://github.com.evil.test/o/r` false.
- [ ] **Step 2:** `cargo test --test ondemand_name` → FAIL.
- [ ] **Step 3: Implement** both files. `github_repo` reuses `register::parse_repo(&format!("{owner}/{name}"))`, never a second parser.
- [ ] **Step 4:** `cargo test --test ondemand_name` → PASS. Commit `feat(ondemand): names, IDs and policy`.

**Done when:** every Review Focus 1 input is a test row and passes.

---

### Task 4: Registry lookups, part one (npm, PyPI, crates.io, Packagist, RubyGems, Go)

Response shapes below were read from the live registries on 2026-12-23; the task re-captures trimmed fixtures so the tests do not depend on them staying that way.

**Files:**
- Create: `src/ondemand/registry.rs`, `tests/ondemand_registry.rs`, `tests/fixtures/registry/{npm,pypi,crates,packagist,rubygems,go}.json`, `scripts/capture-registry-fixtures.sh` (curl + `jq` trimming, like `scripts/capture-contract.sh`)
- Modify: `src/ondemand/mod.rs`

**Interfaces:**
- Produces in `registry.rs`:
  - `pub enum Registry { Npm, PyPi, Crates, Packagist, RubyGems, Go, Maven }` (declaration order is the tie-break order; `Maven` is added by Task 5, leave it out of the first commit).
  - `pub struct Found { pub registry: Registry, pub repo_url: Option<String>, pub homepage: Option<String> }`
  - `pub fn url(registry: Registry, name: &str) -> Option<String>`: the metadata URL, name percent-encoded; `None` when the name cannot exist there (Packagist needs `vendor/pkg`; Go needs a dotted first segment). Endpoints: npm `https://registry.npmjs.org/{name}/latest` (the packument is megabytes), PyPI `https://pypi.org/pypi/{name}/json`, crates `https://crates.io/api/v1/crates/{name}`, Packagist `https://repo.packagist.org/p2/{vendor}/{pkg}.json`, RubyGems `https://rubygems.org/api/v1/gems/{name}.json`, Go `https://proxy.golang.org/{module, uppercase letters as !lower}/@latest`.
  - `pub fn parse(registry: Registry, body: &Value, name: &str) -> Option<Found>`: pure. Fields: npm `repository.url` or a string `repository`, `homepage`; PyPI `info.project_urls` (first of `Source`, `Source Code`, `Repository`, `Code`, `GitHub`, case-insensitive) then `info.home_page`, homepage from `Homepage`/`Documentation`; crates `crate.repository`, `crate.homepage`; Packagist `packages[name][0].source.url`; RubyGems `source_code_uri` then `homepage_uri`/`bug_tracker_uri`; Go `Origin.URL`, and for a module path under `github.com/` the repository is derived from the path without a request.
  - `pub fn clean_repo_url(raw: &str) -> Option<String>`: accepts `https://host/o/r`, `git+https://…`, `git://github.com/o/r`, `http://` (upgraded), `github:o/r`, `o/r` (GitHub), `git@github.com:o/r.git`; strips `.git`, `#fragment`, `/tree/…`, `/blob/…`, a trailing slash; refuses `ssh://`, user info, a path deeper than owner/name after stripping, `file:`; returns the `https://host/owner/name` clone URL via `register::parse_repo`.
  - `pub async fn lookup(registry: Registry, name: &str) -> laravel::Result<Option<Found>>`: `net::get(url, 256 * 1024)`; a 404 is `Ok(None)`; any other error or non-JSON body is `Err` (the caller treats it as "this registry did not answer").
- Read before coding: `http-client.md` (Testing: `client::fake().with(pattern, json)`), `src/ingest/net.rs` (`get` returns `Result<Page, u16>`).

- [ ] **Step 1: Capture fixtures** with `scripts/capture-registry-fixtures.sh` (names: `pino`, `itsdangerous`, `serde`, `monolog/monolog`, `rails`, `github.com/gin-gonic/gin`), values left real except nothing secret exists; commit them.
- [ ] **Step 2: Write the failing tests** `tests/ondemand_registry.rs`:
  - `parse_reads_each_registry_fixture`: each fixture gives the expected `repo_url` (`https://github.com/pinojs/pino`, `https://github.com/pallets/itsdangerous`, `https://github.com/serde-rs/serde`, `https://github.com/Seldaek/monolog`, `https://github.com/rails/rails`, `https://github.com/gin-gonic/gin`) and a `homepage` where the fixture has one.
  - `clean_repo_url_table`: the accepted forms above map to one canonical URL; refused: `ssh://git@github.com/o/r`, `https://u:p@github.com/o/r`, `https://github.com/o`, `https://github.com/o/r/extra/deep`, `file:///etc`, `""`, a 10,000-character string, `https://github.com/o/r\n`.
  - `url_encodes_and_refuses`: `url(Npm, "@scope/pkg")` percent-encodes the slash (`%2F`); `url(Packagist, "pino")` is `None`; `url(Go, "pino")` is `None`; `url(Npm, "a b")` is `None`.
  - `lookup_maps_404_to_none_and_garbage_to_error`: with `client::fake()` returning 404 → `Ok(None)`; returning `"<html>"` → `Err`; returning a 300 KB body → `Err` (byte cap).
  - `lookup_does_not_follow_a_redirect_to_a_private_address`: fake answers 302 with `Location: http://169.254.169.254/` → `Err`.
- [ ] **Step 3:** `cargo test --test ondemand_registry` → FAIL. **Step 4: Implement** the five functions; `Maven` stays out.
- [ ] **Step 5:** `cargo test --test ondemand_registry` → PASS. Commit `feat(ondemand): npm, PyPI, crates.io, Packagist, RubyGems and Go lookups`.

**Done when:** every registry's real shape parses from a committed fixture and every hostile repository URL in Review Focus 2 is refused.

---

### Task 5: GitHub search, llms.txt fallback, Maven, and an authenticated GitHub client

**Files:**
- Create: `src/ondemand/source.rs` (first part), `tests/ondemand_source.rs`, `tests/fixtures/registry/{github_search,maven_search,maven_pom}.json|xml`
- Modify: `src/ondemand/registry.rs` (add `Maven`), `src/ingest/host.rs`, `src/ondemand/mod.rs`

**Interfaces:**
- Produces in `registry.rs`: `Registry::Maven` (last in order); name forms accepted: `group:artifact` or `group/artifact` only, plus a bare `artifact` through `https://search.maven.org/solrsearch/select?q=a:{artifact}&rows=1&wt=json` (that endpoint timed out on 2026-12-23 while the other six answered; it is the one registry whose failure is expected, so it gets its own 3-second budget). The POM at `https://repo1.maven.org/maven2/{group as path}/{artifact}/{latestVersion}/{artifact}-{latestVersion}.pom` is scanned as text for the first `<scm>…<url>…</url>` (`// ponytail: text scan, not an XML parser; ceiling: an scm url that lives in a parent POM`).
- Produces in `source.rs`: `pub async fn github_search(name: &str, min_stars: i64) -> laravel::Result<Option<Found>>`: `GET https://api.github.com/search/repositories?q={name}+in:name&sort=stars&per_page=5` (name percent-encoded; `Authorization: Bearer {token}` when `GITHUB_TOKEN` is set, through the HTTP client directly, see `http-client.md` Authentication); the first item whose `name` equals `name` case-insensitively and `stargazers_count >= min_stars` and not `fork`/`archived`; `repo_url` from `html_url` through `clean_repo_url`. `pub async fn llms_txt(homepage: &str) -> Option<String>`: the homepage must be `https`, pass `net::check_url`, and `{origin}/llms.txt` must answer 200 with a body starting `#` (`net::fetch_optional`, 64 KB); returns that URL.
- Modifies `host.rs`: `RepoMeta` gains `size_kb: Option<i64>` and `archived: bool` (GitHub `size`, `archived`); `metadata` sends the bearer token to `api.github.com` when `GITHUB_TOKEN` is set. A 403/429 from the API (rate limit) stays an `Err` the callers already treat as a warning.

- [ ] **Step 1: Capture** `github_search.json` (`itsdangerous`: the 3,146-star `pallets/itsdangerous` and the 72-star fork-like `discord/itsdangerous-rs`), a Maven search and POM (retry the capture; if `search.maven.org` still times out, write the search fixture from its documented shape and say so in the commit message).
- [ ] **Step 2: Write the failing tests** `tests/ondemand_source.rs`:
  - `search_takes_the_exact_name_with_enough_stars`: the fixture gives `pallets/itsdangerous`; with `min_stars = 5000` gives `None`; a hit named `itsdangerous-rs` is never taken for `itsdangerous`.
  - `search_skips_forks_and_archived`.
  - `search_sends_the_token_only_to_github`: `client::fake()` plus `http.assert_sent(|request| …)`: with `GITHUB_TOKEN=t` the search carries `Authorization: Bearer t`; a registry request never does.
  - `llms_txt_needs_a_real_file`: 200 with `# Title` → `Some("https://docs.test/llms.txt")`; 200 with `<html>` → `None`; a homepage on `http://`, on `127.0.0.1` or on a private address → `None` without any request.
  - `maven_reads_scm_from_a_pom_and_gives_none_without_one`; `maven_bare_name_uses_search_and_survives_a_timeout` (fake `failed_connection()` → `Ok(None)` for the registry, no panic).
  - `metadata_reads_size_and_archived` (extend the existing host tests' pattern in `tests/host.rs`).
- [ ] **Step 3:** `cargo test --test ondemand_source --test host` → FAIL. **Step 4: Implement.** **Step 5:** same command → PASS.
- [ ] **Step 6: Commit** `feat(ondemand): GitHub search, llms.txt probe, Maven, token for the GitHub API`.

**Done when:** a name no registry knows can still be found by GitHub search only above the star floor, and nothing sends the token anywhere but `api.github.com`.

---

### Task 6: `source::resolve`, from a name to one source

**Files:**
- Modify: `src/ondemand/source.rs`, `tests/ondemand_source.rs`

**Interfaces:**
- Consumes: Task 3 (`name::plausible`), Tasks 4 and 5 (`registry::lookup`, `github_search`, `llms_txt`), config `OnDemand`.
- Produces: `pub enum Source { Git { clone_url: String }, Llmstxt { url: String } }` and `pub async fn resolve(name: &str) -> laravel::Result<Option<Source>>`:
  1. Query every registry in `Registry::ALL` concurrently (`task::try_join!` is wrong here: one failing registry must not cancel the rest, so map each future to `Option<Found>` with errors turned into `None` first, then `task::join!`). Everything runs under `task::timeout(config.resolve_seconds)`; a timeout is `Ok(None)` for what has not answered, never an error.
  2. Candidates with a `repo_url` on an allowed host (`policy::host_allowed`) vote by repository (case-insensitive); the winner is the repository with most votes, ties by registry order (Decision 4).
  3. No git candidate: if a candidate has a `homepage`, `llms_txt(homepage)` gives `Source::Llmstxt`; else `github_search(name, min_stars_search)` gives `Source::Git`; else `Ok(None)`.
  4. `source.rs` never writes to the database or the cache.

- [ ] **Step 1: Write the failing tests** (`client::fake()` patterns per registry host):
  - `registries_agree_on_one_repository`: npm, PyPI and crates all say `github.com/a/b`, Packagist says `github.com/c/d` → `a/b`.
  - `a_tie_goes_to_the_fixed_order`: npm says `a/b`, crates says `c/d` → `a/b`.
  - `one_slow_registry_does_not_hold_the_answer`: the fake delays PyPI past `ONDEMAND_RESOLVE_SECONDS=1` (env override) while npm answers → npm's repository, in under 2 s of test time (use the fake's delay feature from `http-client.md`, else `task::sleep` in a `with` callback).
  - `a_disallowed_host_is_dropped`: every registry names `https://evil.test/a/b` → falls through to `None`; one names `gitlab.com/a/b` with `ONDEMAND_HOSTS=github.com` → dropped.
  - `llms_txt_is_the_docs_fallback`: registry has a homepage and no repository, `https://docs.test/llms.txt` exists → `Source::Llmstxt`; the same without the file → search → `None` below the floor.
  - `nothing_found_is_none_not_error`: every registry 404 → `Ok(None)`.
  - `a_registry_error_is_not_fatal`: PyPI returns 500, npm answers → npm's repository.
- [ ] **Step 2:** `cargo test --test ondemand_source` → FAIL. **Step 3: Implement.** **Step 4:** PASS. **Step 5: Commit** `feat(ondemand): resolve a name to a source`.

**Done when:** the six cases pass and the longest `resolve` in tests stays under the configured bound.

---

### Task 7: Status of a library, and the words for each state

**Files:**
- Create: `src/ondemand/status.rs`, `tests/ondemand_request.rs` (first half)
- Modify: `src/ondemand/mod.rs`

**Interfaces:**
- Produces:
  ```rust
  pub enum Status {
      Ready,                                  // default version finalized (generation > 0)
      Pending { eta_seconds: u64 },           // queued or indexing, first generation not served yet
      Failed { reason: String, retry_in_seconds: u64 },   // first run failed, retry not due yet
      RetryDue,                               // first run failed, retry delay passed
      Rejected { reason: String },            // library.state == Disallowed
  }
  pub async fn status_of(slug: &str) -> laravel::Result<Option<Status>>;   // None: no such library
  pub fn pending_text(slug: &str, eta_seconds: u64) -> String;
  pub fn failed_text(slug: &str, reason: &str, retry_in_seconds: u64) -> String;
  pub fn rejected_text(slug: &str, reason: &str) -> String;
  ```
  `eta_seconds` is `config.eta_seconds` minus the seconds since the version's `created_at`, never below 15. `reason` is the version's `error` as one line cut to 200 characters. Texts (exact, they are the contract the demo and tests assert):
  - pending: `{slug} is being indexed. This is not an error. Ask again in about {eta} seconds with the same library ID; until then there is no documentation to return.`
  - failed: `Indexing {slug} failed: {reason}. It will be tried again in about {minutes} minutes. This is not an error in your request.` (`minutes = ceil(retry_in/60)`)
  - rejected: `{slug} cannot be indexed: {reason}.`
  Each text is non-empty, one paragraph, no markdown.
- Read before coding: `models.md` and `queries.md` for the join (library + default version, `first_where`).

- [ ] **Step 1: Write the failing tests** (create rows with the factories under `tests/support`): `ready_when_generation_is_positive`; `pending_for_queued_and_indexing_with_a_shrinking_eta` (use the `time-travel` helper from `testing.md`: after 60 s the eta is 30; after 10 minutes it is 15); `failed_until_the_retry_delay_then_retry_due` (`ONDEMAND_RETRY_MINUTES=60`, error row at t0: `Failed` at +59 min with a positive `retry_in_seconds`, `RetryDue` at +61); `rejected_for_disallowed`; `none_for_an_unknown_slug`; `texts_are_single_line_and_never_empty` (a `reason` containing newlines and 5,000 characters comes out as one line of at most 200).
- [ ] **Step 2:** `cargo test --test ondemand_request` → FAIL. **Step 3: Implement. Step 4:** PASS. **Step 5: Commit** `feat(ondemand): library status and its wording`.

**Done when:** all states and texts are pinned by tests.

---

### Task 8: The request path, with every gate

**Files:**
- Create: `src/ondemand/request.rs` (re-exported from `mod.rs`), `tests/ondemand_request.rs` (second half)
- Modify: `src/ondemand/mod.rs`, `src/ingest/register.rs` (a `register_on_demand` thin wrapper only if `register()` needs the origin; prefer one optional `origin` parameter on the existing function, with its callers updated)

**Interfaces:**
- Consumes: Tasks 2, 3, 6, 7; `register::register`, `IndexLibraryVersion`, `cache`, `rate_limit`.
- Produces:
  ```rust
  pub enum Lookup {
      Disabled,                         // off, implausible name, or an ID that must not trigger
      Ready(String),                    // slug of a finalized library to use instead
      Pending { slug: String, eta_seconds: u64 },
      Failed { slug: String, reason: String, retry_in_seconds: u64 },
      Rejected { slug: String, reason: String },
      Unknown,                          // nothing found (negative-cached)
      Throttled { retry_after_seconds: u64 },
      Busy,                             // pending cap reached
  }
  pub async fn request_by_name(name: &str) -> laravel::Result<Lookup>;
  pub async fn request_by_id(id: &LibraryId) -> laravel::Result<Lookup>;
  pub fn client_network() -> String;  // context key "client_net", else "unknown"
  ```
- Order of `request_by_name` (cheapest first; each step returns early):
  1. `enabled` and `name::plausible`, else `Disabled`.
  2. A library row with a matching name (`name::is_match` against title or slug among libraries whose default version is not finalized, and `origin = on_demand`) → its `Status` mapped to `Lookup` (a `RetryDue` falls through to step 9 for that slug).
  3. Negative cache `ondemand:miss:{normalize(name)}` (value: `"unknown"` or `"rejected:{reason}"`) → `Unknown` / `Rejected`.
  4. `rate_limit::attempt("ondemand:ip:{client_network()}", Limit::per_hour(per_ip))` then `"ondemand:global"` with `Limit::per_hour(global)`; an inner `Err(TooManyAttempts)` gives `Throttled` with its retry-after (read the accessor from `rate-limiting.md` Responses).
  5. Pending cap: count of `origin = on_demand` versions in state `queued`/`indexing` with `generation = 0` ≥ `max_pending` → `Busy`.
  6. `source::resolve(name)`; `None` → cache `unknown` for `miss_ttl_minutes`, `Unknown`.
  7. Compute the slug (`register::slug_for` / `parse_repo`); `policy::slug_allowed` false → cache `rejected:not allowed`, `Rejected`; a library row with that slug exists → `Ready(slug)` when finalized, else its status (the name resolved to something already known).
  8. Licence pre-check (GitHub only, `host::metadata`): `archived`, a licence that is `Some` and not `license::known`, or `size_kb` over `Ingest.max_clone_bytes / 1024` → cache `rejected:{reason}` for `reject_ttl_hours`, `Rejected`; a metadata `Err` is ignored (Decision 6).
  9. `register(...)` with `origin = OnDemand` (an `Exists` race → return that slug's status), `IndexLibraryVersion::new(id).start().unique(format!("index.{id}"))`, return `Pending`.
  `request_by_id` runs steps 1, 2 (by slug), 4–5, 7 (policy), 8, 9 for the slug `github_repo(id)` gives; a miss in step 8 is `Rejected`, with no resolve step; no negative cache for a clean 404 beyond what step 8's result gives (`cache` the not-found under `ondemand:miss:{slug}` too).

- [ ] **Step 1: Write the failing tests** (fakes: `client::fake()` for GitHub API and registries, `workflow::fake()` for starts):
  - `an_unknown_name_registers_and_starts_one_run`: npm fake gives `github.com/acme/widget`, GitHub API fake gives MIT → `Pending { slug: "/acme/widget", eta_seconds: 90 }`, one `libraries` row with `origin = on_demand`, `workflows.assert_started::<IndexLibraryVersion>()` once.
  - `two_concurrent_misses_share_one_run` (`task::join!` of two `request_by_name`): one library row, one start, both `Pending` with the same slug.
  - `a_second_call_costs_no_quota_or_lookup`: after the first, `http.assert_sent_count` does not grow and the per-IP counter is untouched (`ONDEMAND_PER_IP_PER_HOUR=1`: a second call still gets `Pending`, not `Throttled`).
  - `unknown_is_remembered`: all registries 404 → `Unknown`; a second call sends no request; after `travel` past `miss_ttl_minutes` it looks up again.
  - `per_ip_limit` (`=2`): third distinct name from the same `client_net` → `Throttled`; from another network → allowed. `global_limit` (`=2`) across networks. `pending_cap` (`ONDEMAND_MAX_PENDING=1`): a second new name → `Busy`, nothing registered.
  - `hostile_names_never_reach_the_network`: every Review Focus 1 name → `Disabled`, `http.assert_nothing_sent()`, no quota used.
  - `rejected_is_cached_and_never_registered`: GitHub fake `license: null` → `Rejected`, no library row, second call sends nothing; `ONDEMAND_DENY=/acme/*` → `Rejected` without a licence request.
  - `a_name_that_resolves_to_a_known_library_is_ready`: finalized `/pinojs/pino` exists, npm says it → `Ready("/pinojs/pino")`, no registration.
  - `retry_after_a_failed_run`: error row → `Failed` until the delay, then step 9 starts a new unique run (`Started` once, the library row reused).
  - `request_by_id_maps_to_github`: `/acme/widget` → `Pending`; `/websites/x`, `/github.com/a~b`, an ID of an existing disallowed library → `Disabled`.
  - `disabled_by_default`: `ONDEMAND_ENABLED` unset → `Disabled`, nothing sent.
  - `an_off_switch_mid_flight`: pending library keeps reporting its status when `ENABLED` goes false (status is read-only), but no new registration happens.
- [ ] **Step 2:** `cargo test --test ondemand_request` → FAIL. **Step 3: Implement** in the order above, one function per step so the order is visible. **Step 4:** PASS.
- [ ] **Step 5: Commit** `feat(ondemand): request path with limits, caches and dedupe`.

**Done when:** every gate has a test that fails if the gate is removed, and the order (cheap before network before database writes) is asserted by `hostile_names…` and `a_second_call_costs…`.

---

### Task 9: Licence gate for on-demand libraries in the pipeline

**Files:**
- Modify: `src/ingest/pipeline.rs` (`fetch_and_stage`, after the licence is determined at `pipeline.rs:~96-143`), `tests/ondemand_license.rs` (create)

**Interfaces:**
- Consumes: `Library.origin` (Task 2), `license::known`, `license::detect`.
- Produces: a run of a library with `origin = OnDemand` and `is_default` whose resolved licence (`fetch.license` or the host's) is `None` or not a `license::known` identifier ends with `workflow::fatal(...)` carrying `licence {id|none} is not an OSI-approved licence we index`, after setting `libraries.state = Disallowed`, deleting what was staged (as `apply_owner_state` does for `disallow`) and leaving the version `generation = 0`. Operator-origin libraries are untouched.
- Read before coding: the `fetch_and_stage` licence block and `apply_owner_state` (reuse its delete-and-disallow code through one small function rather than copying it).

- [ ] **Step 1: Write the failing tests** (local git repos via `tests/support/git.rs`, `app.workflow(...)`): `on_demand_mit_repo_indexes`; `on_demand_repo_without_a_licence_is_disallowed` (`state == Disallowed`, `generation == 0`, run failed, `Status::Rejected` from Task 7, absent from `resolve_libraries`); `on_demand_proprietary_text_is_rejected` (a `LICENSE` saying "All rights reserved"); `operator_origin_without_a_licence_still_indexes` (regression); `host_licence_is_used_when_the_file_is_missing` (API fake gives MIT, repo has no file → indexes).
- [ ] **Step 2:** `cargo test --test ondemand_license` → FAIL. **Step 3: Implement. Step 4:** `cargo test --test ondemand_license --test index_library_version --test ingest_git` → PASS. **Step 5: Commit** `feat(ingest): on-demand libraries need an OSI licence`.

**Done when:** the pre-check of Task 8 is an optimisation only: removing it still rejects every non-OSI library, after one clone.

---

### Task 10: `resolve-library-id` and `/api/v2/libs/search` on a miss

**Files:**
- Create: `src/http/middleware/client_network.rs`, `tests/ondemand_resolve.rs`
- Modify: `src/http/middleware/mod.rs`, `src/routes/api.rs`, `src/routes/mcp.rs`, `src/retrieval/resolve.rs`, `src/retrieval/mod.rs`, `src/http/handlers/libs.rs`, `src/mcp_tools.rs`, `crates/context9-core/src/format.rs`, `crates/context9-core/tests/core.rs`

**Interfaces:**
- Produces: `#[middleware] async fn client_network(request: Request, next: Next) -> Response` calling `laravel::context::add("client_net", request.ip_network())` (read `context.md` and `middleware.md`; attach it to the `/mcp` route and the `/v2/libs/search`, `/v2/context` routes). `retrieval::resolve_with_on_demand(library_name, query, limit) -> laravel::Result<Vec<SearchResult>>` = `resolve_libraries` plus the miss handling below; both the MCP tool and `libs::search` call it.
- Behaviour: take the fuzzy results; if any `name::is_match(library_name, &r.title, &r.id)` → return them unchanged (no lookup, no cost). Otherwise `ondemand::request_by_name`:
  - `Pending` → prepend one `SearchResult { id: slug, title: <repo name>, description: pending_text(..), branch: "", last_update_date: <now ISO>, state: "initial", total_tokens: 0, total_snippets: -1, stars/trust/benchmark/source: None, versions: [] }`.
  - `Ready(slug)` → prepend that library's result (fetched like `resolve_libraries` does, by slug).
  - `Failed` → a result with `state: "error"` and `failed_text`; `Rejected` → no result (the agent gets the existing ranked list or the empty text), because a result with an ID invites a `query-docs` call that cannot succeed; `Unknown`/`Disabled`/`Busy`/`Throttled` → results unchanged (`Throttled` and `Busy` add a final line of text only on the MCP side, see below).
  - Also, independent of a miss: libraries whose default version is not yet served and whose `origin = on_demand` and `is_match` the asked name are prepended as pending results (so a second `resolve-library-id` for the same name is stable and free). They never appear for a non-matching name, so ranking of finalized libraries is untouched.
- `format_result` in `crates/context9-core/src/format.rs` skips the `Code Snippets` line when `total_snippets == -1`.
- MCP text for `Throttled`/`Busy` with no other results: `New libraries are being added at a limited rate. Try this lookup again in about {n} minutes.`; HTTP side: `Throttled` → 429 `rate_limited` with `Retry-After` (as the framework's throttle renders, so the existing error rendering in `src/app.rs` applies), `Busy` → 200 with the unchanged (possibly empty) results.

- [ ] **Step 1: Write the failing tests** `tests/ondemand_resolve.rs`:
  - `a_miss_lists_the_library_as_indexing` over MCP: `app.post("/mcp")` with `resolve-library-id {libraryName: "widget"}` and the fakes of Task 8 → `isError == false`, text contains `- Library ID: /acme/widget`, `being indexed`, no `Code Snippets` line; `/api/v2/libs/search` gives a result with `state == "initial"`, `totalSnippets == -1`.
  - `an_exact_match_triggers_nothing`: seeded `/acme/demo`, ask `demo` → `http.assert_nothing_sent()`, `workflows.assert_nothing_started()`.
  - `a_fuzzy_neighbour_does_not_suppress_the_lookup`: `/acme/demo-tools` exists, ask `demo` → lookup happens.
  - `ranking_is_not_polluted`: pending `/acme/widget` plus finalized `/acme/widget-extra`: asking `widget-extra` returns only the finalized one first and no pending entry; asking `widget` returns the pending entry first, then fuzzy results.
  - `a_second_resolve_is_free_and_stable`: same body, `http.assert_sent_count` unchanged.
  - `throttled_over_mcp_is_text_not_an_error`; `throttled_over_http_is_429_with_retry_after`.
  - `malformed_json_on_mcp_still_gives_a_parse_error`: body `{` → JSON-RPC `-32700` (the middleware must not read the body).
  - core: `format_skips_the_snippet_line_for_minus_one`.
- [ ] **Step 2:** `cargo test --test ondemand_resolve --test mcp_tools --test api_v2 -p context9-core` → FAIL. **Step 3: Implement. Step 4:** the same plus `cargo test --workspace` → PASS. **Step 5: Commit** `feat(ondemand): resolve-library-id answers a miss with an indexing result`.

**Done when:** the upstream formatter would render the pending result (asserted by the same line checks used in `tests/mcp_tools.rs`), existing contract fixtures still pass, and a name that is already served never leaves the database.

---

### Task 11: `query-docs` and `/api/v2/context` on a miss

**Files:**
- Modify: `src/retrieval/search.rs` (keep `query_context` pure; add `retrieval::query_or_request(request, budget) -> laravel::Result<Answer>` where `Answer` is `Context(ContextAnswer)` or `Unavailable(Lookup)`, which both entry points call), `src/mcp_tools.rs`, `src/http/handlers/context.rs`, `tests/ondemand_context.rs` (create)

**Interfaces:**
- Behaviour on `ContextOutcome::NotFound` only (a found library with an unknown version keeps today's fallback): `ondemand::request_by_id(&library_id)` then:
  - `Pending` → **MCP**: `ToolResult::ok(pending_text)` (not an error, never empty). **HTTP**: `202`, `Retry-After: {eta}`, `Content-Type: text/plain; charset=utf-8`, body `pending_text`; with `type=json`: `202` `{"state":"indexing","libraryId":slug,"retryAfter":eta,"message":pending_text}`.
  - `Ready(slug)` (cannot happen for an ID request; the ID is the slug) is not produced.
  - `Failed` → MCP `ok(failed_text)`, HTTP `202` with `Retry-After: {retry_in}` and the same JSON shape with `"state":"error"` (a retry is scheduled, so it is still "ask again later", not a 4xx).
  - `Rejected` → today's not-found path with the reason as the message: HTTP `404` `{"error":"library_not_found","message":rejected_text}`, MCP `ToolResult::error(rejected_text)`.
  - `Throttled` → HTTP `429 rate_limited` with `Retry-After`; MCP `ok` with the throttle text of Task 10 (a tool error would make agents stop; the text tells them to retry later).
  - `Busy`, `Unknown`, `Disabled` → today's `NOT_FOUND_TEXT` 404 / tool error.
- A pending library asked **by ID** while it already has a row reports its status via `request_by_id` step 2 at no quota cost.

- [ ] **Step 1: Write the failing tests** `tests/ondemand_context.rs`: `unknown_id_over_mcp_says_indexing_without_isError` (text equals `pending_text("/acme/widget", 90)`); `unknown_id_over_http_is_202_with_retry_after` (status, header `retry-after: 90`, plain-text body non-empty) and the `type=json` shape; `polling_does_not_restart_or_spend_quota` (ten calls, one `Started`, `ONDEMAND_PER_IP_PER_HOUR=1` never trips); `after_the_run_finishes_the_same_call_returns_snippets` (run the workflow with `app.workflow(..)` and `fake_embeddings()`, repeat the call → 200 with `Source:` lines); `failed_then_retried` (run fails → 202 error state; after `travel` past the delay → pending again); `rejected_is_a_404_with_the_reason`; `a_known_library_with_an_unknown_version_still_falls_back` (regression); `an_unknown_websites_id_is_a_plain_404`; `quota_exhausted_is_429_over_http_and_text_over_mcp`; `empty_body_never_happens` (every non-404 status above has a non-empty body).
- [ ] **Step 2:** `cargo test --test ondemand_context --test api_v2 --test mcp_tools` → FAIL. **Step 3: Implement. Step 4:** PASS. **Step 5: Commit** `feat(ondemand): query-docs answers an unknown library with an indexing status`.

**Done when:** all of Review Focus 5 that concerns `query-docs` is a passing test and contract fixtures are unchanged.

---

### Task 12: Recover from a stalled queue

A run can be lost (worker down, job table cleared): the version stays `queued` and every call answers "ask again in 15 seconds" forever.

**Files:**
- Create: `src/ondemand/requeue.rs`, `tests/ondemand_requeue.rs`
- Modify: `src/console/mod.rs` (a second scheduled task), `src/ondemand/status.rs`

**Interfaces:**
- Produces: `pub async fn requeue_stalled() -> laravel::Result<u64>`: for every `origin = on_demand` default version with `generation = 0`, state `queued` or `indexing`, `updated_at` older than `ONDEMAND_STALE_MINUTES`, and no unfinished `index_runs` row updated within that window, start `IndexLibraryVersion::new(id).start().unique(format!("index.{id}"))` (a live run makes it `Existing`, a no-op), returns how many starts were `New`. Scheduled `.every_five_minutes().without_overlapping_for(10.minutes()).on_one_runner()` as `refresh-due` is.
- `Status::Pending` gains nothing; instead, a version older than `3 × stale_minutes` still pending reports `Failed { reason: "the indexer is not running", retry_in_seconds: stale }`-style text so an agent stops polling (documented in the failed text, tested below).

- [ ] **Step 1: Write the failing tests:** `a_lost_run_is_started_again` (queued version 20 min old, no workflow row → one `New` start); `a_live_run_is_left_alone` (an active workflow with the key → `Existing`, count 0); `a_fresh_queued_version_is_left_alone`; `operator_libraries_are_ignored`; `a_long_stalled_version_stops_saying_ask_again_in_15` (status text names the stalled indexer); `the_schedule_has_the_task` (`laravel::testing` schedule listing, as the M3 refresh test does).
- [ ] **Step 2:** `cargo test --test ondemand_requeue` → FAIL. **Step 3: Implement. Step 4:** PASS. **Step 5: Commit** `feat(ondemand): requeue stalled on-demand runs`.

**Done when:** killing the worker for an hour and restarting it ends with the library indexed, without operator action.

---

### Task 13: Demo, conformance check, and docs

**Files:**
- Modify: `scripts/demo.sh`, `docs/DEMO.md`, `docs/CONTRACT.md`, `docs/QUICKSTART.md`, `docs/PLAN.md`, `.env.example`

- [ ] **Step 1: Demo step "A library nobody added".** With `ONDEMAND_ENABLED=true` in the demo's environment (set by `stack.sh`, not by `.env`): through the upstream client (`@upstash/context7-mcp@4.9.19`, as the demo's last step does) call `query-docs {"libraryId":"/pallets/click","query":"how do I add a command line option"}` on a database that has never seen `pallets/click`; print the "being indexed … about N seconds" text; poll the same call every 15 s (printing only changes) until snippets arrive or 5 minutes pass; print the first snippet's `Source:` line and the `libraries.origin` row. Same for `resolve-library-id {"libraryName":"click"}` first (the miss lists `/pallets/click` as indexing). The demo asserts, with `jq`/`grep`, that the first answer is `isError: false` and contains `being indexed`, and exits non-zero if it never turns into snippets.
- [ ] **Step 2: Docs.** `CONTRACT.md`: new section "Unknown libraries (on-demand)" with the pending, failed, rejected, throttled answers for both MCP and HTTP exactly as in Tasks 10 and 11, a note that `state: "initial"` and `totalSnippets: -1` are what the upstream client skips, and one more row in the conformance table recorded from Step 1's run. `QUICKSTART.md`: the `ONDEMAND_*` settings, the operator controls (Decision 8), the stack (`scripts/stack.sh`, compose profile `app`), the GitHub token and why (60/hour without it), and a correction of the sentence that says a first-run failure is retried by the scheduler (Decision 7). `PLAN.md`: a short §6 "On-demand ingestion (T42)" pointing here, and §5's "Community-submitted libraries" paragraph updated (submission without an operator is now on-demand with the same checks). `DEMO.md`: the new step in the numbered list.
- [ ] **Step 3: Verify.** Full `scripts/demo.sh` on a clean `CONTEXT9_DATA_DIR` ends zero; `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` green with the baseline's passed count plus this plan's new tests; `npm run types:check` untouched (no frontend change).
- [ ] **Step 4: Cleanup.** Delete `$SCRATCH/context9-ondemand-*` directories created, stop the stack (`scripts/stack.sh down`, `docker compose down`), report what was deleted and kept.
- [ ] **Step 5: Commit** `docs: on-demand ingestion in the contract, the demo and the quickstart`.

**Done when:** a clean checkout, one script, and an unmodified upstream MCP client turns an unknown library into documentation with no manual step.

---

## Self-review

- **Spec coverage:** call 1 (resolution) Tasks 3–6, 8; call 2 (never block, clear text, 202 pattern, README decision) Tasks 7, 10, 11 and Decision 5; call 3 (dedupe, negative cache) Task 8 (unique run, `miss` and `rejected` caches, failed-run row, Task 7 retry); call 4 (limits, cap, OSI, existing guards, stars, operator off) Tasks 2, 3, 8, 9 and Decisions 4, 6, 8, 9; call 5 (worker and scheduler) Task 1, plus recovery Task 12; call 6 (ranking while indexing) Task 10 `ranking_is_not_polluted`.
- **Type consistency:** `Lookup`/`Status` variants are used with the same names in Tasks 7, 8, 10, 11, 12; `Source`, `Found`, `Registry` in Tasks 4–6; config field names in Task 2 are the ones Tasks 3–12 read.
- **Verified against the code and docs, not memory:** queue name `indexing` (`src/workflows/index_library_version.rs:32`); `refresh::run_due` filters `l.state = 'active'`; `resolve_libraries` only lists libraries with a served default version; `format_result` always prints `Code Snippets`; tests use `client::fake()`, `workflow::fake()` and `app.post("/mcp")` as in `tests/api_repos.rs` and `tests/mcp_tools.rs`; registry JSON shapes were read from the live services on 2026-12-23 (Maven's search endpoint timed out, so its shape is the documented one and Task 5 says so).
- **Unverified, to check in the task that needs it:** the exact accessor for the retry-after of `TooManyAttempts` (Task 8, `rate-limiting.md` Responses); whether `laravel::context::get` is visible inside the MCP `Tool::call` future (Task 10 has a test that fails if not; the fallback is to pass `client_network()` through `ToolResult` arguments by wrapping `store` in `src/http/handlers/mcp.rs`); crates.io's user-agent policy (the `context9bot/0.1` agent is what `net` already sends; if crates.io rejects it, add a contact URL).
