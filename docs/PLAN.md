# context9: implementation plan

Free, MIT, self-hostable alternative to [Context7](https://github.com/upstash/context7): up-to-date library docs for AI coding agents, served over MCP. Stack: **Laravel for Rust** (Laravel Rust).

Status: M1 to M4 are done (local tags `m1` and `m2`). **M5 is done, deploy-ready on Laravel Cloud, not deployed**: [docs/m5/SUMMARY.md](m5/SUMMARY.md) has the evidence, [docs/ops/GO-LIVE.md](ops/GO-LIVE.md) is the owner's step list. Going public is decided at go-live (see [Decisions](#7-decisions-owner-resolved)). **M6 is built on the `m6-launch` branch; neither launched nor public**: [docs/m6/SUMMARY.md](m6/SUMMARY.md) has the evidence and the deviations, [docs/ops/LAUNCH.md](ops/LAUNCH.md) and [docs/ops/GO-PUBLIC.md](ops/GO-PUBLIC.md) are the owner's steps.

## 0. Findings this plan rests on

### 0.1 Context7 contract (read from `upstash/context7`, clone at `$SCRATCH/context9-ref`)

- The open-source part is clients only. `packages/mcp` is a thin MCP server; every tool calls the hosted API. **The API base URL is overridable (`CONTEXT7_API_URL`, default `https://context7.com/api`), so the unmodified upstream MCP server and CLI will work against context9 if we serve the same `/v2` routes.** That is our conformance test and a free fallback client.
- MCP tools that matter (the "drop-in" surface). Same names, argument names, annotations (`readOnlyHint`, `idempotentHint`, `openWorldHint`):
  - `resolve-library-id` `{ query: string, libraryName: string }`. Returns text: one block per result (`- Title`, `- Context7-compatible library ID`, `- Description`, `- Code Snippets`, `- Source Reputation` High/Medium/Low/Unknown, `- Benchmark Score`), blocks joined by `\n----------\n`. Empty result: `No documentation libraries found matching your query.`
  - `query-docs` `{ libraryId: string, query: string, language?: string, version?: string }`. Returns the API's plain text. Empty body gives a fixed "Documentation not found or not finalized for this library…" message.
  - Other tools (`get-upgrade-guide`, `submit-docs-feedback`, `diff-code`, `grep-code`, `glob-code`, `read-code`, `find-symbol`) are experimental, off by default. **Out of scope** except feedback (M4).
- Library ID: `/org/project`, optionally `/org/project/version` or `/org/project@version`. Non-GitHub sources use `/websites/<name>`, `/llmstxt/<name>`, `/openapi/<name>`.
- API routes to mirror (all under `/api`): `GET /v2/libs/search?query&libraryName` returns `{results:[{id,title,description,branch,lastUpdateDate,state,totalTokens,totalSnippets,stars,trustScore,benchmarkScore,source}]}`. `GET /v2/context?query&libraryId&language&version[&type=json|txt]` returns text by default, or `{codeSnippets:[{codeTitle,codeList:[{code,…}],…}],infoSnippets:[{content,…}]}`. `POST /v2/add/repo/{github,gitlab,bitbucket,git}`, `/v2/add/{openapi,llmstxt,website}` and `POST /v1/refresh` take submissions. `POST /v2/feedback` takes feedback. Errors are `{error,message}` with 401/404/429 mapped to the messages in `packages/mcp/src/lib/api.ts`.
- Per-repo config is `context7.json`: `projectTitle, description, branch, folders, excludeFolders, excludeFiles, rules, previousVersions[{tag|branch}], disallow, redirect`. context9 reads `context9.json` and falls back to `context7.json`, so existing libraries work unchanged.
- What gets indexed (docs): `.md .mdx .markdown .rst .txt .adoc .html .ipynb`, PDF/DOCX; raw source only as a fallback when there are no docs; English only.
- Still to capture (T03): the exact text layout of `/v2/context`. Record shape only, do not copy their content.

### 0.2 What "Laravel Rust" is today

Source of truth: `laravel-rust` **0.4.0** when this plan was written (released 2026-12-16, Rust 1.99, edition 2024); the app is on **0.5.0** now, with docs bundled in the crate (`~/.cargo/registry/src/*/laravel-rust-0.5.0/docs/*.md`, also at laravel.com/rust/docs). Built on Axum + Tokio. Conventions follow an internal reference app. Layout: `src/app.rs`, `src/routes`, `src/http/handlers`, `src/models`, `src/console`, `database/migrations`, tests with `#[laravel::test]`.

Internal packages show the package pattern (service provider, migrations, commands, `Fake`s).

| Need | Laravel Rust 0.4 has | Gap |
| --- | --- | --- |
| Web/API | Router, middleware, `Throttle` (token bucket per user/IP), validation, Inertia + React, sessions, social login, API-token guards | none |
| Database | Postgres/MySQL/SQLite, models, migrations, schema builder with `table.vector(name, dims)`, `vector_index`, `full_text`; query builder `db::search` (Postgres `websearch`, `relevance()`), `similar_to` / `cosine_distance` on pgvector; `db::raw!` / `db::query!` for CTEs | RRF fusion helper (small; spike T02 decides) |
| Search | `search` feature: `#[model(searchable)]`, `database` engine, `.semantic()`, `.hybrid().weights()`, one app-wide `embed_with` hook | Does not call any embedding provider; fixed `embedding` column name; unverified fit for version-scoped, token-budgeted retrieval (T02) |
| Queues | database/Redis/SQS drivers, unique jobs, batches, chains, retries, `--concurrency`, failed jobs | none |
| Durable pipelines | `#[workflow]` with persisted `run.step`, `sleep`, `wait_for`, parallel steps | none (steps may resume on another worker, so file state must go through the DB) |
| Scheduling, console, processes, HTTP client, cache, rate limiter, events, testing fakes | yes (`laravel::process` for `git`, `client::` with retries/streams/fakes) | none |
| MCP server | Nothing in the framework. The internal reference app hand-rolls JSON-RPC (2026-07-28 and legacy versions). `rmcp` 3.x is the official Rust SDK | **Package: `laravel-mcp`** |
| LLM/embedding client | Only an OpenAI streaming example in the HTTP client docs | **Package: `laravel-ai`** (M1). Since M3, 0.5's `ai` feature (providers, embeddings, agents, structured output, fakes) does this, and `laravel-ai` is gone |
| Docs parsing/chunking | Nothing | **Crate: `context9-parser`** (framework-agnostic, publishable) |
| Website crawler | Nothing | **Package: `laravel-crawler`** (M2) |
| Git host metadata (stars, license, default branch) | Nothing | thin client |

## 1. Architecture

```
            agents (Claude Code, Cursor, …)
                 │ MCP stdio                    │ MCP streamable HTTP
         ┌───────▼────────┐                     │
         │ context9 (CLI) │── HTTPS /api/v2 ────┤
         │ mcp|search|docs│                     │
         └────────────────┘              ┌──────▼────────────────────────┐
                                         │ context9-server (Laravel Rust) │
                                         │  routes: /api/v2/*, /mcp, web  │
                                         │  retrieval service             │
                                         │  queue workers + workflows     │
                                         │  scheduler (refresh)           │
                                         └───┬──────────────┬────────────┘
                                             │              │
                        Postgres 17 + pgvector       embeddings server (OpenAI-compatible,
                        (data, jobs, FTS, vectors)   local model, e.g. Ollama / llama.cpp / TEI)
                                             │
                          git (shallow clone) · websites · llms.txt · OpenAPI
```

Workspace crates:

- `crates/context9-core`: DTOs for the `/v2` API, library-ID parser, text formatters, MCP tool definitions. No framework dependency.
- `crates/context9-parser`: md/mdx/rst/html/ipynb to sections and code blocks, plus chunker and token counter. Publishable.
- `crates/context9-cli`: binary `context9`: `mcp` (stdio proxy to an API URL), `search`, `docs`, `add`. Thin and needs no database, so users install a small binary.
- Repo root: the Laravel Rust app (package `context9`, lib named `app`): models, handlers, jobs, workflows, console commands; the workspace members are `crates/*`. Server ops use the framework's own `laravel` commands (`laravel library:add …`).
- Gap packages built in-repo first, extracted to their own repos once stable: `laravel-mcp`, `laravel-crawler` (and `laravel-ai` until M3 replaced it with the framework's `ai` feature).

Ingestion (workflow `IndexLibraryVersion`, one run per library version):
1. **Resolve**: ref to commit SHA (`git ls-remote`); skip if SHA unchanged.
2. **Fetch and parse** (one step, one worker): shallow, blobless, sparse clone via `laravel::process`; apply `context9.json` filters; parse in `task::spawn_blocking`; write `documents` + staged `snippets` rows. Everything after this reads the DB only, since workflow steps can resume on another worker.
3. **Embed**: a job batch of ~64 snippets per job calls the embeddings server; the workflow `wait_for`s the batch's `finally` callback.
4. **Finalize**: in one transaction, flip the version to `finalized` and delete the previous generation's snippets. Readers never see a half-indexed version.
Unique jobs (`#[job(unique)]`) stop duplicate indexing of one version. Failures keep the previous finalized generation serving.

**Deterministic extraction first, LLM second.** Context7 uses an LLM to extract titled snippets. Docs are already structured: a snippet is a fenced code block plus its heading path and the prose paragraph before it, or a prose section ("info" snippet). That costs nothing and is reproducible. A local LLM enrichment step was built in M3 and dropped in M4, as the eval showed it hurt (`docs/eval/DECISIONS.md`).

Retrieval (`query-docs`):
1. Resolve `libraryId` + `version` (exact, then closest: same major for ranges like `^15.4.3`, else default). The response says which version it served.
2. Embed the query (LRU cache).
3. Two candidate lists, each filtered by `library_version_id`: vector (cosine, top 100) and full-text (`websearch_to_tsquery`, top 100).
4. Fuse with reciprocal rank fusion (k=60); release history weighs 0.3 unless the question is about versions; boost by `language`; keep one snippet per section (M4, `docs/eval/RESULTS.md`).
5. Pack to a token budget (default ~5k, the size agents get from Context7), dedupe near-duplicates, append library `rules`, format as Context7 text.
Small per-version filtered scans use an exact scan (btree on `library_version_id`, then sort by distance), which is fast to tens of thousands of snippets per version. HNSW with iterative scan arrives in M4 when the corpus needs it.

`resolve-library-id` ranks libraries by `pg_trgm` + FTS over title, slug and aliases, then a library-level description embedding for the `query`, then a trust score (stars, freshness, snippet count, owner-claimed, feedback).

## 2. Tech stack and reasons

| Piece | Choice | Reason |
| --- | --- | --- |
| Language/framework | Rust 1.99, `laravel-rust` 0.5 (`database-postgres`, `ai`), Axum underneath | Owner's mandate; one static binary, low RAM, which keeps hosting free-tier sized |
| DB | PostgreSQL 17 + `pgvector` + built-in FTS + `pg_trgm` | One store for data, jobs, vectors and text; all supported by the framework's builder; self-host is `docker compose up` |
| Queue | `database` driver (Postgres) | No Redis to run. Move to Redis only if job throughput needs it |
| Embeddings | Any OpenAI-compatible `/v1/embeddings` server. Default: open-weights model on CPU through Ollama or llama.cpp. Candidate: `nomic-embed-text` v1.5 (768-d, Apache-2.0), or a 384-d `bge-small` if storage matters (decided: 768-d, see §7) | Zero per-token cost; hosted APIs stay swappable by URL |
| Reranker | Dropped in M4: `bge-reranker-base` on CPU took 13.5 s a query and lost MRR (`docs/eval/DECISIONS.md`) | — |
| LLM enrichment | Removed in M4: on the eval it lost hit@5 and MRR and cost up to 100 times a re-index (`docs/eval/DECISIONS.md`) | — |
| Git | `git` CLI through `laravel::process` | Simplest, battle-tested; no libgit2/gix build weight |
| MCP | `laravel-mcp`: own dispatch (extracted from the internal reference app, handles protocol versions) or `rmcp` underneath. Decide in T11 | rmcp is the official SDK and the reference app's code already implements the newest protocol revision |
| CLI | `clap` + `reqwest`/rustls in `context9-cli` | Small client binary, no DB |
| Frontend (M5) | Inertia + React + Tailwind (framework default) | Matches the internal reference app |
| Ops | Sentry, uptime and server-timing packages, Docker Compose | compose for self-hosters |

Version/API checking: Laravel Rust APIs here come from the version-matched docs bundled with `laravel-rust` (0.4.0 when written, 0.5.0 since; what the owner's `AGENTS.md` mandates), not memory. Context7's own quota ran out mid-planning, so **unverified**: exact Ollama embedding request/response fields, pgvector iterative-scan setting names, and rmcp feature flag names. Each task that touches them must verify first (T07, T11, T29).

## 3. Data model

All keys are `bigint` identities. `*_at` are timestamps.

- **libraries**: `slug` unique (`/org/project`), `kind` (git|website|llmstxt|openapi), `title`, `description`, `repo_url`, `host`, `default_branch`, `license`, `stars`, `trust_score`, `state` (queued|active|disallowed|redirect), `redirect_to`, `config` jsonb (parsed `context9.json`), `rules` jsonb, `description_embedding vector(N)`, `claimed_by`, `last_indexed_at`.
- **library_versions**: `library_id`, `label` (`latest`, `v15.4.3`), `git_ref`, `commit_sha`, `is_default`, `source` (default|config|operator), `state` (queued|indexing|finalized|error), `error`, `total_snippets`, `total_tokens`, `generation` (int, for atomic swap), `indexed_at`, `checked_at` and `check_failures` (refresh). Unique (`library_id`, `label`).
- **documents**: `library_version_id`, `path`, `url`, `kind` (md|mdx|rst|html|ipynb|openapi|llms), `content_hash`, `bytes`, `title`.
- **snippets**: `library_version_id`, `document_id`, `generation`, `kind` (code|info), `title`, `description`, `language`, `code` null, `content`, `source_url`, `token_count`, `position`, `content_hash`, `embed_hash`, `tsv tsvector` (generated, GIN), `embedding vector(N)` null until embedded, `quality` smallint. Indexes: btree (`library_version_id`, `generation`), GIN on `tsv`; HNSW added in M4.
- **Embedding reuse** (M3, instead of an `embedding_cache` table): `snippets.embed_hash` is the SHA-256 of the model, the document prefix and the embedded text, and a staged snippet copies the vector of any snippet with the same hash. Re-indexing and new versions embed only changed snippets; vectors live only in `snippets`, so nothing needs evicting.
- **index_runs**: `library_version_id`, `workflow_run_id`, `stage`, `stats` jsonb, `error`, `started_at`, `finished_at`. Feeds the library status page.
- **submissions** (M5): `url`, `submitted_by`/`ip_hash`, `status` (pending|accepted|rejected), `reason`.
- **api_keys, users** (M5), **feedback** (`library_id`, `snippet_id`, `rating`, `comment`, `client`), **query_stats** (M3: `library_id`, `day`, `queries`; no query text stored, for privacy).
- Framework tables: `jobs`, `failed_jobs`, job batches, workflow tables, cache.

Sizing rule of thumb (to be measured in T37): ~7 KB per snippet at 768-d float4 (3 KB vector, ~2 KB text, tsv and indexes); `halfvec` or 384-d cut it by 20–40%.

## 4. Milestones

| M | Outcome | Tasks |
| --- | --- | --- |
| **M1** smallest usable (done) | Index one GitHub repo (Markdown docs, local embeddings) and answer `query-docs` / `resolve-library-id` over MCP on a laptop. Upstream Context7 MCP also works against it | T01–T14 |
| **M2** more sources (done) | MDX, RST, HTML, ipynb, `context9.json`, llms.txt, OpenAPI, websites, GitLab/Bitbucket, README fallback | T15–T21 |
| **M3** versions and freshness (done) | Tags/branches as versions, version resolution, embedding reuse, scheduled refresh, optional LLM enrichment (dropped in M4) | T22–T25 |
| **M4** ranking quality (done) | Eval harness first, then reranker, library trust score, tuning, HNSW, feedback; numbers in `docs/eval/RESULTS.md`, verdicts in `docs/eval/DECISIONS.md` | T26–T30 |
| **M5** hosting (done, deploy-ready on Laravel Cloud, not deployed) | Accounts and free keys, web UI, community submission and moderation, caching and rate limits, observability, deploy, capacity report | T31–T37 |
| **M6** public launch (done as prepared: not deployed, not public) | Docs and client install guides, seeded corpus, security/licence review, open the repo, releases | T38–T41 |

Rule: M4's eval harness (T26) is cheap, so build it right after M1 if ranking feels off; it has no dependency beyond T09.

## 5. Keeping it free forever

**Cost model.** Cost is dominated by storage and one-off embedding compute, not by traffic. Reads are two SQL halves (an exact vector scan of one version, measured at 75 ms p95 for 10,000 snippets on 1 CU, and full text) plus one query embedding, and they are highly cacheable.

Measured on 2026-12-25 ([COSTS.md](COSTS.md) has the method, the arithmetic and the raw tables); the estimates this section began with are gone.

| Stage | Corpus | Disk | Box | Cost (measured or priced from Laravel Cloud's rates) |
| --- | --- | --- | --- | --- |
| Launch | 260 seeded libraries, about 401k snippets (cap 300) | 4.5 GB (11.2 KB a snippet at 1024 dimensions, 1,543 snippets a library in the seed sample) | Laravel Cloud Starter: Flex 2 GiB app and workers, Serverless Postgres 0.25 to 1 CU | about $50 a month after the plan's credits, 10k queries a day included |
| What 1 CU keeps in memory | about 250 libraries, 384k snippets | 4 GB | the same, Postgres at 1 CU | about $50; past it reads get slower ([COSTS.md](COSTS.md#the-seeded-launch-corpus)) |
| 10× | 1,000 libraries, 1.06M snippets | 12 GB | Growth, Postgres 4 CU | $223 to $386 a month; levers: `halfvec`, fewer dimensions, a library-size cap, HNSW per the recipe in COSTS.md |
| Indexing compute | 1M snippets | n/a | hosted model: 23.5 snippets a second, $1.30 per million; Ollama on 1.5 CPUs: 1.41 a second | 12.5 hours and $1.30 hosted; 8.7 days on CPU (PLAN's earlier 50 to 150 a second was wrong by 35 to 100 times) |

Levers: response cache keyed on (library, version, query hash) behind a free CDN (many agents ask the same questions); embedding reuse by `embed_hash`; only re-index when `ls-remote` SHA changes; refresh cadence by popularity; a library cap per stage so growth is a conscious decision.

**Rate limiting without paywalls.** Framework `Throttle` token bucket, per IP for anonymous callers and per key for free keys. No monthly quotas and no tiers that sell access.
- Anonymous reads: generous burst, steady rate low enough to stop scrapers (start 60/min/IP, tune in T34).
- Free API key (GitHub login, self-served): higher rate. It raises limits and attributes submissions; it never unlocks features.
- Writes (submit, refresh): 5/day/IP anonymous, more with a key.
- Under load, shed quality before access: serve only cached or lexical results, and only then 429 with `Retry-After`.
- Abuse: temporary bans, not payment walls. Self-hosting is the pressure valve: one binary plus `docker compose`.

**Community-submitted libraries.** Submission without an operator is on-demand ingestion (T42): an agent asking for a library nobody added queues it, through the same checks (public repo on an allowed host, OSI licence, has docs, size caps), per-network and global hourly limits and a cap on pending runs. `POST /v2/add/repo/*` stays operator-only until a web form (T32, T33) feeds the same validation step, then the queue. Owners steer parsing with `context9.json`/`context7.json`. Moderation queue plus report/takedown (`disallow`). Seed corpus from package-registry top lists (T39). Funding for infra via GitHub Sponsors/OpenCollective; nothing is gated on it.

**Safety of ingesting arbitrary input** (applies to T06, T17, T19, T33): `git` with hooks disabled, no submodules, `GIT_TERMINAL_PROMPT=0`, size and time caps, never execute repo content; SSRF guard (block private/link-local ranges, re-check after redirects) for crawler and git URLs; treat `rules` and snippet text as untrusted (they reach agents, so prompt-injection screening and a report path are required).

## 6. Task breakdown

Each task is sized for one implementing agent. Conventions for every task: follow `AGENTS.md` conventions of the internal reference app (read the matching bundled Laravel Rust doc first), write tests with `#[laravel::test]`, run `cargo fmt`, `cargo clippy --all-targets`, `cargo test`, scratch/target dirs under `$SCRATCH/context9-*`, and run the ai-slop-cleaner pass on touched files. "Deps" are the tasks that must be merged first.

### M1: first usable

**T01 Workspace scaffold.**
Goal: empty but building project. Scope: Cargo workspace with the four crates (§1), app skeleton in the internal reference app's shape (`src/app.rs`, routes, console), `compose.yaml` (pgvector Postgres 17, embeddings server), `.env.example`, MIT `LICENSE`, CI (fmt, clippy, test). Deps: none. Done when: `cargo test` green; `docker compose up -d` then `laravel migrate` works on an empty DB.

**T02 Fit spike.**
Goal: confirm the framework pieces before committing. Scope: throwaway code proving `table.vector` + `vector_index`, `similar_to`, `db::search` + `relevance()`, an RRF query via `db::query!`, `Snippet::search().hybrid()` against a version-filtered table, a job batch + `workflow wait_for` fan-out, `Throttle`. Write `docs/spikes/laravel-rust-fit.md`: what works, what is missing, and the go/no-go on the framework `search` feature vs a hand-rolled RRF (default: hand-rolled). Deps: T01. Done when: the note exists and each gap in §0.2 is confirmed or corrected.

**T03 Context7 contract capture.**
Goal: pin the compatibility target. Scope: script that records response shape from `context7.com` (`/v2/libs/search`, `/v2/context` as text and JSON, 401/404/429 bodies) into `tests/fixtures/context7/` with content scrubbed to placeholders; write `docs/CONTRACT.md` with routes, params, JSON shapes, the text layout, error messages, and the tool descriptions/schemas copied from `packages/mcp` with MIT attribution. Deps: none. Done when: `CONTRACT.md` is enough to implement T10 and T12 without reading upstream again.

**T04 Data model and migrations.**
Goal: schema from §3 for M1 tables. Scope: migrations for `libraries`, `library_versions`, `documents`, `snippets` (generated `tsv`, GIN, `vector(N)` with N from T07 decision, default 768), `index_runs`, `embedding_cache`; models, factories, relationships. Deps: T01, T02. Done when: `migrate` and `migrate:fresh` pass on pgvector Postgres; model/factory tests pass.

**T05 `context9-parser` v0 (Markdown).**
Goal: Markdown to snippets, no I/O. Scope: CommonMark parse (verify crate choice), heading-path tracking, fenced code blocks with preceding prose, info snippets for prose sections, token counter, chunk limits (code never split mid-block unless oversize), YAML front matter title; golden tests on ≥5 real docs pages. Deps: T01. Done when: golden tests pass; documented snippet struct (`kind,title,description,language,code,content,source_anchor`).

**T06 Git fetcher.**
Goal: safe checkout of a repo ref to a temp dir. Scope: shallow + blobless + sparse clone via `laravel::process`, ref resolution (branch/tag/SHA), `ls-remote` SHA check, hooks/submodules/credential prompts off, size/time caps, file listing with ignore rules, cleanup on drop; tests against a local bare repo. Deps: T01. Done when: tests prove caps and hook-disabling work; scratch dir configurable.

**T07 `laravel-ai` v0: embeddings client.**
Goal: provider-agnostic embeddings. Scope: OpenAI-compatible `/v1/embeddings` client on `laravel::http::client` (batching, retries, timeout, dimension check), service provider + env config, `Fake` for tests, adapter to `app.search().embed_with`; pick and document the default model/dimension (§7 decision 4); compose service running it; verify the request/response fields against the server's current docs. Deps: T01. Done when: unit tests with fakes pass; an `#[ignore]` integration test embeds text against the compose server and checks dimensions.

**T08 Ingestion workflow v0.**
Goal: index a repo end to end. Scope: `IndexLibraryVersion` workflow (resolve, fetch+parse into `documents`/staged `snippets`, embed batch, atomic finalize with `generation`), unique jobs, `index_runs` stats, failure handling that keeps the old generation; commands `library:add <owner/repo> [--ref]`, `library:reindex`, `library:remove`. Deps: T04, T05, T06, T07. Done when: a feature test indexes a local fixture repo with faked embeddings; manual run indexes one real small repo with the compose embedder.

**T09 Retrieval service.**
Goal: the search brain, no HTTP. Scope: library-ID parser and version resolver in `context9-core`; `resolve-library-id` ranking (trgm + FTS + description similarity); `query-docs` hybrid retrieval with RRF, token-budget packer, dedupe, Context7-shaped text/JSON formatters per T03; query-embedding LRU. Deps: T03, T04, T07 (T08 for real data; factories suffice for tests). Done when: seeded-DB tests assert ranking order, version fallback and token budget; benchmark note: p95 retrieval on 100k synthetic snippets.

**T10 `/api/v2` compatibility routes.**
Goal: Context7 API clone for reads. Scope: `GET /api/v2/libs/search`, `GET /api/v2/context` (txt/json), error bodies and statuses per CONTRACT, base `Throttle`, request logging without query text. Deps: T09. Done when: contract tests pass against fixtures **and** the unmodified upstream MCP server run with `CONTEXT7_API_URL=http://localhost:…/api` answers both tools (record the manual check in `docs/CONTRACT.md`).

**T11 `laravel-mcp` v0.**
Goal: reusable MCP server for Laravel Rust. Scope: study the reference app's MCP code and `rmcp` 3.x, decide extract-vs-wrap and record why; `Tool` trait with JSON-schema from types; `initialize`/`tools/list`/`tools/call`/`ping`, protocol-version negotiation (as the reference app does); streamable-HTTP route helper (`route.post("/mcp", …)`) and a stdio runner; test helpers. Deps: T01. Done when: an example echo tool passes a scripted MCP client (initialize, list, call) over both transports and works in MCP Inspector or Claude Code.

**T12 context9 MCP tools.**
Goal: the drop-in tools. Scope: `resolve-library-id` and `query-docs` registered with upstream names, argument names/types, annotations, reworded descriptions (keep the "call resolve first", "max 3 calls" guidance), outputs from T09; server `instructions`; mounted at `/mcp`. Deps: T09, T11. Done when: tool-list JSON matches upstream's argument schema (test); both tools work from Claude Code over HTTP against local data.

**T13 `context9-cli` v0.**
Goal: installable client. Scope: `context9 mcp` (stdio MCP server that proxies to `CONTEXT9_API_URL`, reusing `laravel-mcp`), `context9 search <name>`, `context9 docs <id> <query>`, config via env/flags, `--help`; release build under 15 MB target. Deps: T10, T11. Done when: `claude mcp add context9 -- context9 mcp` works against a local server; CLI tests use a mock API.

**T14 M1 demo and docs.**
Goal: someone else can reproduce M1. Scope: README quickstart (clone to answer in ≤ 10 commands), a 10-query smoke list with expected top snippets, known limits. Deps: T08, T12, T13. Done when: a clean machine follows the README and passes the smoke list; M1 tagged.

### M2: more sources

**T15 Parser: MDX + ipynb.** Goal: MDX (strip JSX/imports, keep code and prose, handle `<Tabs>`/`<CodeGroup>` wrappers) and Jupyter (markdown + code cells). Deps: T05. Done when: golden tests on real MDX docs and a notebook.

**T16 Parser: RST/Sphinx, AsciiDoc, HTML.** Goal: remaining formats (`code-block`/`literalinclude` directives, admonitions, HTML to Markdown with boilerplate removal). Deps: T05. Done when: golden tests per format; unsupported directives degrade to text, never panic (fuzz smoke test).

**T17 `context9.json` support.** Goal: owner-controlled parsing. Scope: schema + validation (`projectTitle, description, branch, folders, excludeFolders, excludeFiles, rules, previousVersions, disallow, redirect`), also read `context7.json`, glob matching with `excludeFolders` precedence, default exclude lists, unknown-field tolerance with reported warnings, rules screening hook. Deps: T08. Done when: tests cover the precedence rules and malformed files; warnings visible in `index_runs`.

**T18 llms.txt and OpenAPI sources.** Goal: two non-git kinds. Scope: `library:add --kind llmstxt|openapi <url>`; llms.txt link following with caps; OpenAPI 3.x to per-endpoint snippets (path, params, request/response examples); slugs `/llmstxt/…`, `/openapi/…`. Deps: T08, T16. Done when: indexing a real llms.txt and a real OpenAPI spec returns usable `query-docs` answers.

**T19 `laravel-crawler` and website source.** Goal: polite crawler. Scope: robots.txt, sitemap, depth/page caps, per-host rate limit, SSRF guard, content extraction to Markdown, change detection by ETag/hash; `library:add --kind website <url>`. Deps: T16. Done when: crawls a local test site and respects robots/limits in tests; SSRF tests pass for private and redirected targets.

**T20 README/examples fallback.** Goal: libraries with no docs folder still answer. Scope: when no doc files remain after filtering, index README, `examples/`, and doc comments heuristically; flag `quality` low. Deps: T08. Done when: a docs-less fixture repo yields snippets and is labeled as fallback in `resolve-library-id` output.

**T21 More git hosts and metadata.** Goal: GitLab, Bitbucket, generic git URLs; stars/license/default-branch metadata. Scope: a small client; `POST /v2/add/repo/{gitlab,bitbucket,git}` routes. Deps: T08, T10. Done when: each host path covered by faked-HTTP tests; metadata populates `libraries`.

### M3: versions and freshness

**T22 Versions.** Goal: index and serve more than the default branch. Scope: tag discovery and `previousVersions`, per-version workflow runs, `/org/project/<v>` and `@<v>` IDs, resolver for ranges (`^15.4.3`) and "closest" fallback with the served version named in output. Deps: T08, T17, T09. Done when: tests for exact, range, missing and fallback cases; `query-docs` reports the version served.

**T23 Embedding cache and incremental reindex.** Goal: cheap re-indexing. Scope: use `embedding_cache` by (`content_hash`, model); skip unchanged documents; measure savings on a two-version repo. Deps: T22. Done when: re-indexing an unchanged repo makes zero embedding calls (test); changed file re-embeds only its snippets. Status after M3: built as `snippets.embed_hash` reuse, no separate table.

**T24 Scheduled refresh.** Goal: docs stay current. Scope: scheduler task that compares `ls-remote` SHA, cadence by popularity tier, `POST /v1/refresh`, GitHub webhook endpoint (signature-verified), docs for a GitHub Action. Deps: T08, T22. Done when: tests for cadence and no-op on unchanged SHA; webhook signature tests.

**T25 Optional LLM enrichment.** Goal: better titles/descriptions where the deterministic ones are weak. Scope: `laravel-ai` chat client (OpenAI-compatible), batch job, hardened prompt that ignores instructions in docs, output validation, cache by content hash, feature flag. Deps: T07, T08. Done when: runs against a local model on a fixture; keep/drop decided with T26 numbers. Status after M3: built behind `ENRICH_ENABLED` (off by default) through `laravel-rust`'s `ai` feature. Removed in M4 on T26's numbers (`docs/eval/DECISIONS.md`).

### M4: ranking quality

**T26 Eval harness.** Goal: measure ranking. Scope: query set format (query, library, version, expected snippet or doc paths), `eval:run` command computing recall@k, MRR and token count, JSON report, CI gate on regression; seed ≥100 queries over ≥10 libraries (written by us, no copied Context7 data). Deps: T09, T14. Done when: a baseline report is committed and CI fails on a regression threshold. (May start right after T14.) Status after M4: `eval/` holds 127 questions over 12 libraries pinned to tags and 39 recorded resolution cases; `eval:run` reports hit@k, recall@5, MRR, token waste, duplicate and history shares and latency against an eval stack of its own (`scripts/eval-stack.sh`), with tune and holdout splits, `--set` and `scripts/eval-sweep.sh`; `eval:run --baseline eval/baseline.json` exits 1 on a fall. CI runs the offline parts (`tests/eval_*.rs`); the replay needs the indexed corpus, so it is run by hand (`docs/eval/README.md`).

**T27 Reranker.** Goal: optional cross-encoder step. Scope: `laravel-ai` rerank client (`/rerank` style), config flag, timeout and skip-on-load path, compose service. Deps: T09, T26. Done when: eval shows effect (win or drop it); degrade path tested. Status after M4: dropped. `bge-reranker-base` on four CPU cores took 13.5 s a query and lowered MRR 0.737 → 0.668; the implementation is reverted (`docs/eval/DECISIONS.md`).

**T28 Library ranking and trust score.** Goal: better `resolve-library-id`. Scope: trust score from stars, freshness, snippet count, ownership, feedback; map to High/Medium/Low/Unknown; aliases; "benchmark score" computed from our own eval where available, else omitted. Deps: T21, T26. Done when: eval set of ambiguous names ("react", "next", "prisma") ranks the right library first. Status after M4 and its review: a stored trust score drives Source Reputation (12/12 corpus libraries classed), weighted to what an owner cannot set (stars, repository age, an operator adding it, snippets full at 50; provenance, freshness and ratings one point together); a name matching the ID comes first, then a title match, operator libraries before on-demand ones within each; the alias list is gone, as registries are asked for every name, every pick needs 100 stars and a repository carrying the name wins within ten times the stars of another. `resolve_top1` 8/12 → 12/12, wrong sources 3 → 0, and the review's 10 live names all resolve as recorded (`docs/eval/RESULTS.md`).

**T29 Retrieval tuning and scale.** Goal: quality and speed at larger corpora. Scope: RRF weights, `language` boost, near-duplicate collapse, snippet quality scoring, HNSW index with iterative scan (verify pgvector settings) or `halfvec` where measured useful. Deps: T26. Done when: eval improves or holds, p95 latency reported at 1M snippets. Status after M4 and its review: a section's best code and best prose snippet, release history at 0.3 unless the question is about versions, 100 candidates per ranking, and a full-text fallback that matches any word; on B1, MRR 0.708 → 0.730 (holdout 0.703 → 0.706), code@10 0.775 → 0.800, history share 0.164 → 0.042, token waste 0.899 → 0.916 (M4 alone reached MRR 0.737 by dropping the answering code: code@10 0.500). Snippet quality scoring was not built (one stub among the misses). HNSW was measured and not added; 1M is extrapolated (`docs/spikes/retrieval-latency.md`).

**T30 Feedback.** Goal: close the loop. Scope: `POST /v2/feedback`, `submit-docs-feedback` MCP tool, storage, and a view for moderators. Deps: T12, T10. Done when: tool and route tested; feedback feeds `trust_score` input. Status after M4 and its review: built, off unless `FEEDBACK_ENABLED=true`; ratings from the last year move the trust score once a library has 5, at most 3 per network (an IPv4 address or an IPv6 /48), limited per IPv4 address, IPv6 /64 and /48 and throttled at 60 a minute; `feedback:list` is the moderator's view.

### M5: hosting

**T31 Accounts and free keys.** Goal: identity without payment. Scope: GitHub social login, free API keys (hashed, `ctx9sk-` prefix), `Authenticate::via` token guard on API and MCP, per-key `Throttle`. Deps: T10, T12. Done when: anonymous and keyed limits differ in tests; keys revocable. **Done** (Tasks 6–8): GitHub login keeping only the id and login, free keys hashed at rest, anonymous 60 and keyed 600 calls a minute, keys revocable; `tests/auth_github.rs`, `tests/api_keys.rs`, `tests/limits.rs`.

**T32 Web UI.** Goal: human-facing site. Scope: Inertia/React pages: search, library page (versions, snippet counts, index status, run logs, `context9.json` help), submit-library form, status page, install snippets per client. Deps: T31, T21. Done when: pages work end to end with `inertia-frontend` conventions; type-check and lint pass. **Done** (Tasks 1, 11–14): `/`, `/libraries`, library pages, `/login`, `/account`, `/submit`, `/report`, `/admin/queue`, `/admin/status`; `npm run types:check` and `npm run check` pass. The four operator pages were never opened in a browser: GO-LIVE step 8.

**T33 Submission and moderation pipeline.** Goal: safe community growth. Scope: validation (public, OSI license, docs present, size caps), moderation queue, reports, denylist, takedown via `disallow`, prompt-injection screening for snippets and `rules`, security review of fetch/crawl paths. Deps: T17, T19, T31. Done when: tests for each rejection reason and takedown; written threat model in `docs/SECURITY-MODEL.md`. **Done** (Tasks 4, 9, 10): on-demand and submitted libraries pass the same checks (public, OSI licence, docs present, size caps), a moderation queue, reports, takedown via `disallow`, a screen for snippets, and `docs/SECURITY-MODEL.md`.

**T34 Caching and rate limits.** Goal: cheap at scale. Scope: response cache for `/context` and `/libs/search` (key = library, version, query hash), `ETag`/`Cache-Control` for CDN, tuned anonymous limits, load-shedding order from §5. Deps: T10, T31. Done when: load test shows hit-rate effect and shedding order; limits documented. **Done** (Tasks 15, 16, 23): answers cached by library, generation and query with ETags and `private, max-age=300`; shedding goes lexical, then 503, then 429; `docs/m5/LOADTEST.md` has the hit-rate and shedding tables.

**T35 Observability and backups.** Goal: run it unattended. Scope: error reporting, uptime, server timing, metrics (OTel feature or Prometheus endpoint), alerting on stuck indexing and queue depth, nightly `pg_dump`/WAL archiving to free object storage, restore drill, runbook. Deps: T14. Done when: restore drill performed and recorded. **Done** (Tasks 17–19, 21): JSON access lines, `/metrics` behind a token, alerts to a webhook, optional Sentry, `/ready`; daily encrypted dumps, and a restore drill recorded in `docs/ops/RESTORE-DRILL.md` (three rows, one from the Cloud-like rehearsal).

**T36 Deployment.** Goal: reproducible prod. Scope: Dockerfile and release image, single-box compose/systemd recipe, optional Kubernetes manifests (web, workers, scheduler, migrate job), staging environment, CI deploy. Deps: T35. Done when: staging serves `/mcp` and `/api/v2` from CI-built image. **Done** (Tasks 20, 22, 23): the hosted path is Laravel Cloud (`docs/ops/LARAVEL-CLOUD.md`, `deploy/cloud.env.example`), the build measured against Cloud's 15 minutes (`docs/ops/BUILD.md`), a self-host compose behind Caddy, and 14 of 14 hostile-traffic checks passing on a Cloud-like rehearsal (`docs/m5/REHEARSAL.md`). Staging from CI is replaced by the rehearsal; nothing is deployed.

**T37 Capacity and cost report.** Goal: replace estimates with numbers. Scope: index 500 real libraries on target hardware; measure bytes/snippet, indexing throughput, p50/p95 latency, RAM; update §5. Deps: T29, T36, T39. Done when: `docs/COSTS.md` with measured numbers and a recommended box size. **Done** (Task 24): `docs/COSTS.md`. Measured instead of the 500-library index (embedding takes 1.41 snippets a second on a CPU, so 500 libraries would take 4.3 days): 12 libraries and synthetic rows to 1M. The recommended box is Cloud Starter, about $45 a month.

### M6: public launch

**T38 Docs site and client guides.** Goal: adoption path. Scope: docs for Claude Code, Cursor, VS Code, Codex, Gemini CLI etc. (`url` and `command` configs), self-host guide, `context9.json` reference, API reference, own `llms.txt`; index context9's own docs into itself. Deps: T14, T32. Done when: each client guide tested by following it.

**T39 Seed corpus.** Goal: useful on day one. Scope: generator for top-N libraries from npm/PyPI/crates/Go lists mapped to repos, bulk submit through T33 validation, retry/report failures, curated first 500. Deps: T33, T24. Done when: ≥500 libraries finalized with a quality report (failures, empty docs).

**T40 Launch readiness.** Goal: safe to open. Scope: licence and takedown policy, `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT`, issue templates, trademark/name check, dependency audit (`cargo audit`, `cargo deny`), release binaries for macOS/Linux/Windows, publish extracted `laravel-mcp`, `context9-parser`, `laravel-crawler` crates, then make the repo public. Deps: T37, T38, T39. Done when: checklist signed off by the owner; public repo and first release exist.

**T41 (dropped).** SQLite lite mode, decision 7.

**M6 as built** (`docs/superpowers/plans/2026-12-25-context9-m6-launch.md`; evidence in `docs/m6/SUMMARY.md`). Deviations from T38 to T40: the client guides are Markdown in the repository, not a docs site, and only Claude Code, the stdio binary and Context7's client were run; the seed list is 300 libraries, not 500, of which the owner seeds 260, and it was rehearsed on 25, not indexed in full; releases are Linux and macOS, not Windows, rehearsed locally and never run on GitHub; the three extracted crates are not published; going public, releasing and indexing context9's own docs are the owner's (`docs/ops/GO-PUBLIC.md`).

### On-demand ingestion (T42)

**T42 On-demand ingestion.** Goal: a library nobody added is indexed the first time an agent asks for it. Built as planned in `docs/superpowers/plans/2026-12-23-context9-ondemand-ingestion.md`: a `resolve-library-id` miss is looked up in seven package registries, an unknown `/owner/name` ID is read as a GitHub repository, and the run is queued, never run inline; the call answers "being indexed" with when to ask again. The settings, gates and operator controls are in QUICKSTART ("On-demand libraries"); the answers are in CONTRACT ("Unknown libraries (on-demand)"); `scripts/demo.sh` shows it with an unmodified upstream client.

### Website quality (a later milestone)

Seen on the demo's `/websites/laravel-news.com`; none of it comes from M4's code, and M4's eval has no website library to measure it with (the M4 review's notes). Each needs data the index does not hold yet:

- **Recency.** A "latest release" question gets a 2018 archive page first: no document or snippet has a date. Needs a document date at crawl time (sitemap `lastmod`, `article:published_time`, a `/YYYY/MM/` path), then a recency boost for website libraries on version-like or "latest" questions, measured on a small website question set.
- **Archive pages eat the crawl budget.** The crawler queues sitemap URLs in sitemap order, then follows links breadth-first within 200 pages and depth 3, with no notion of an article. Needs newest-first by `lastmod`, and skipping pagination, tag, category and author listings (or pages that are mostly links).
- **Boilerplate indexed as snippets** (newsletter testimonials). The cheapest: snippets carry `content_hash`, so drop a website snippet whose hash is on more than about 30 % of the site's pages at index time, and later extract the main content.

Parallelism after T01: T02, T03, T05, T06, T07, T11 are independent; T04 follows T02; T08 and T09 follow their inputs; T10 and T12 can run side by side.

## 7. Decisions (owner, resolved)

1. **Name.** `context9` is final. Serve Context7-compatible `/v2` routes and tool names; all descriptions are reworded in our own words, no Context7 branding.
2. **Licensing.** Index only OSI-licensed public sources; honour `disallow`; publish a takedown policy at launch.
3. **Hosting.** Target $0 at launch (free-tier ARM VM, off-box backups). GitHub Sponsors/OpenCollective welcome; nothing is gated.
4. **Embeddings.** `nomic-embed-text` v1.5, 768-d, on CPU behind an OpenAI-compatible endpoint. Store as `halfvec(768)` if the framework supports the halfvec ops we need; **it does not in `laravel-rust` 0.4.0** (no `halfvec` in schema builder or query builder), so the column is `vector(768)`. Revisit halfvec in T29 via raw SQL if storage needs it.
5. **Gap packages.** `laravel-mcp`, `laravel-ai`, `laravel-crawler` are built inside this repo first and extracted later; MIT. (M3: `laravel-ai` was replaced by `laravel-rust` 0.5's `ai` feature.)
6. **Auth.** Anonymous read access. An optional free key via GitHub login raises limits only.
7. **Local mode.** Postgres via `docker compose`; no SQLite mode (T41 is dropped).
8. **Out of scope.** Experimental code tools, diff/upgrade guides, Docs7/Ask sites, private-repo indexing.
9. **Visibility.** Going public is decided after M5.
10. **Extraction.** Deterministic extraction only: the M4 eval dropped LLM enrichment (`docs/eval/DECISIONS.md`).
11. **Toolchain.** Rust 1.99 and `laravel-rust` 0.4 accepted.

The M1 implementation plan is `docs/superpowers/plans/2026-12-23-context9-m1.md`.
