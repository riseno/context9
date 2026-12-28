# Quickstart

## Self-host quickstart

Only Docker with Compose is needed:

```shell
git clone https://github.com/riseno/context9 && cd context9
cp .env.example .env
docker compose --profile app build
sed -i.bak "s|^APP_KEY=.*|APP_KEY=$(docker run --rm context9 key:generate --show)|" .env && rm .env.bak
docker compose --profile app up -d --wait
scripts/pull-embedding-model.sh
docker compose --profile app exec server context9-server library:add pinojs/pino --sync
curl 'http://127.0.0.1:8000/api/v2/context?libraryId=/pinojs/pino&query=redact'
```

The server now answers MCP at `http://127.0.0.1:8000/mcp`. It stores its database and models under `./storage/docker`. If ports 8000, 5432 or 11434 are taken, set `SERVER_PORT`, `POSTGRES_PORT` or `OLLAMA_PORT` in `.env` (and use your port in the `curl`). Stop it with `docker compose --profile app down`.

## Develop on the host

From a clone to MCP answers about one indexed library, [pino](https://github.com/pinojs/pino), on your machine. You need Docker, a Rust toolchain (1.99 or newer), git 2.37 or newer (an older git cannot pin the address context9 checked, so context9 refuses to contact a remote with it) and, for the last steps, [Claude Code](https://claude.com/claude-code) or another MCP client.

```shell
git clone https://github.com/riseno/context9 && cd context9
cp .env.example .env && cargo run -- key:generate
docker compose up -d --wait && scripts/pull-embedding-model.sh
cargo run -- migrate
cargo run -- library:add pinojs/pino --sync
cargo run
```

Docker Compose starts Postgres and Ollama (their data goes to `CONTEXT9_DATA_DIR`, `./storage/docker` by default), `scripts/pull-embedding-model.sh` downloads the `nomic-embed-text` model (274 MB), and `library:add` indexes `pinojs/pino` (about 460 snippets; the first `cargo run` compiles the server, and embedding them on a laptop CPU takes about 7 minutes). `cargo run` then serves the API and MCP at `http://127.0.0.1:8000` (set `SERVER_PORT` in `.env` to use another port). Leave it running and use a second terminal:

```shell
cargo build --release -p context9-cli
target/release/context9 docs /pinojs/pino "How do I redact sensitive fields?"
claude mcp add --transport http context9 http://127.0.0.1:8000/mcp
claude mcp add context9-stdio -- "$PWD/target/release/context9" mcp
```

The `docs` command prints the snippets that `query-docs` returns; `target/release/context9 search pino` prints what `resolve-library-id` returns. Add the server to Claude Code over HTTP (`/mcp`), or over stdio through the `context9` binary, which forwards to the API at `CONTEXT9_API_URL` (default `http://127.0.0.1:8000/api`). Then ask Claude Code something like "use context9 to show me how to create a child logger in pino".

To run queued index runs and the scheduled refresh too, start the whole stack instead of `cargo run`: `scripts/stack.sh up` starts the server, the queue worker (`queue:work --queue=indexing,default --concurrency=2`), the on-demand libraries' worker (`queue:work --queue=ondemand --concurrency=1`) and the scheduler (`schedule:work`) in the background, with pid files and logs in `storage/logs/{server,worker,worker-ondemand,scheduler}.{pid,log}`; `scripts/stack.sh status` and `scripts/stack.sh down` check and stop them. In Docker, `docker compose --profile app up -d --wait` builds one image (`Dockerfile`) and runs the migrations, then the same four processes; it reads `APP_KEY` from `.env`, and the server answers on `127.0.0.1:SERVER_PORT` (8000). Each service restarts after a crash or a restart of Docker, so the stack outlives the shell that started it, until `docker compose --profile app stop` (or `down`).

To run the tests, build the frontend first (`npm ci && npm run build`: the web shell tests render pages from `public/build` and fail without it), then `cargo test --workspace` against the Postgres in `DATABASE_URL`, whose database the tests wipe.

Index another repository with `cargo run -- library:add <owner>/<repo> --sync`; `library:reindex` and `library:remove` take the library ID, such as `/pinojs/pino`. The upstream Context7 MCP server also works against context9: start it with `CONTEXT7_API_URL=http://127.0.0.1:8000/api` (see [CONTRACT.md](CONTRACT.md#conformance-check)).

Embeddings go through `laravel-rust`'s `ai` feature, to an OpenAI-compatible provider named `embeddings` configured by the `EMBEDDINGS_*` settings in `.env.example`; context9 adds the `nomic-embed-text` task prefixes itself and does not retry a failed request (an indexing step is retried by its workflow, and a client retries a failed query). An index run embeds one `EMBEDDINGS_BATCH_SIZE` batch per call, one batch at a time per worker process, and saves each as it returns: `EMBEDDINGS_TIMEOUT_SECONDS` bounds one batch, never a wait behind another run's, and a retried embed step resumes after the last saved batch. A batch that fails is sent again in halves, down to one text, and the compose `app` profile sends batches of 8 to its CPU Ollama, which embeds one text at a time anyway. The embed step is tried 12 times over about four hours (30 seconds, 2 and 10 minutes, then every 30 minutes) before a busy server fails the run. A big library embeds in slices of `EMBEDDINGS_SLICE_SECONDS` (600), each a queue job of its own, so it never holds a worker past the queue's hour per job, and the runs queued behind it take their turns between slices. The HTTP client's usual 30 seconds per request does not apply to the embeddings or query embeddings server, since one batch on a CPU can take longer. A query's embedding gives up after `EMBEDDINGS_QUERY_TIMEOUT_SECONDS` (20), under the request's 30 seconds, as an agent is waiting, and the query is then ranked by full text alone, which matches any of the question's words (beside the vector ranking, full text needs all of them); it is an error only when full text matches nothing either. On the eval corpus with no embeddings server, that answers all 127 questions, hit@5 0.622 against 0.850 with the vectors (`docs/eval/RESULTS.md`). One CPU server works through an index run's batches first, so a query sent behind them can wait past the request's 30 seconds: `EMBEDDINGS_QUERY_URL` sends query embeddings to a second server, and the compose `app` profile runs one (`query-embeddings`, the same models directory). On the demo host, with two index runs embedding, a query embedding took 23 s or more on the shared server and 3 to 5 s on its own. Query embeddings are also counted against `QUERY_EMBED_TOKENS_PER_DAY` (2,000,000 tokens a day, UTC; 0 for none), past which queries answer from full text while index runs go on embedding. A snippet whose embedding space (the model, and the size asked for), document prefix and text hash like another snippet's (`snippets.embed_hash`, any version or library) copies that vector instead of being embedded again, so re-indexing an unchanged repository makes no embedding request and a new version embeds only what changed. To change the model or the vector size, follow [Switching the embedding model](#switching-the-embedding-model).

## Try it locally

`scripts/demo.sh` shows the whole path on a real library, [itsdangerous](https://github.com/pallets/itsdangerous), indexed at its default branch (`latest`) and at its tag `2.1.2`:

1. Docker Compose starts Postgres and Ollama, the server is built, the migrations run and both versions are indexed.
2. `scripts/stack.sh up` starts the server on port `DEMO_PORT` (8091), the queue workers and the scheduler, which stay running.
3. `resolve-library-id` over MCP finds the library, and `query-docs` answers one question with the version `2.1.2`, the range `^2.1` and no version, naming the version that answered.
4. `library:refresh` finds both refs unchanged and starts nothing.
5. The upstream Context7 MCP server, `@upstash/context7-mcp@4.9.19` from npm, unmodified, runs against context9.
6. A library nobody added, [markupsafe](https://github.com/pallets/markupsafe), is indexed on demand because that client asked for it.

It needs what the section above needs, plus `jq` and Node.js with `npx`, and ports 5432, 11434 and `DEMO_PORT` free. It prints Markdown, so `scripts/demo.sh | tee demo-transcript.md` keeps a transcript; a second run skips what is already there. To connect a client to it, use the commands above with its port. `scripts/stack.sh down && docker compose down` stops it.

## Embeddings

Two profiles are supported, both set by the `EMBEDDINGS_*` settings in `.env.example`.

**Self-hosted** (the code's defaults, and the compose stack's): Ollama serving `nomic-embed-text` at its 768 dimensions, with the `search_document: ` and `search_query: ` prefixes and `EMBEDDINGS_REQUEST_DIMENSIONS` unset. Nothing leaves the machine and nothing is billed; a query embeds in tens of milliseconds, and a laptop CPU embeds about one snippet a second.

**Hosted**: OpenRouter's `qwen/qwen3-embedding-8b`, asked for 1024 dimensions:

```shell
EMBEDDINGS_URL=https://openrouter.ai/api/v1
EMBEDDINGS_MODEL=qwen/qwen3-embedding-8b
EMBEDDINGS_DIMENSIONS=1024
EMBEDDINGS_REQUEST_DIMENSIONS=1024
EMBEDDINGS_DOCUMENT_PREFIX="search_document: "
EMBEDDINGS_QUERY_PREFIX="search_query: "
EMBEDDINGS_QUERY_TIMEOUT_SECONDS=5
EMBEDDINGS_API_KEY=<from a secret, never committed>
```

Leave `EMBEDDINGS_QUERY_URL` unset: the one provider takes queries beside index runs. The prefixes are nomic's, set on purpose: an empty `EMBEDDINGS_*_PREFIX` counts as unset, and the prefix defaults apply to nomic only. On the eval (127 questions, the same index otherwise) it answers better than nomic: hit@5 0.913 to 0.929 against 0.850, MRR 0.759 to 0.764 against 0.730, code@10 0.887 against 0.800 (three runs; `docs/eval/RESULTS.md` has them, and the same index with no prefix on either side, which tied on hit@5 and MRR and was behind on hit@3 and hit@10); the model's own 4096 dimensions did no better at four times the storage, and the model card's `Instruct:` query prefix did not help. A prefix is not part of the embedding space, so changing one later needs the same `library:reembed` procedure as a model change. The key is required: in production an `https://` embeddings server with an empty `EMBEDDINGS_API_KEY` stops the server, the workers and the scheduler, and the key never appears in a log line, an error or `config:check`. Give it a spending limit in OpenRouter's key settings, as every snippet indexed and every new query is billed. At $0.01 per million tokens (other upstreams list up to $0.04): the eval's 12,698 snippets embedded in 846 s for $0.0165; a million snippets are about 138 million tokens, $1.38 (plus OpenRouter's fee for buying credits) and about 19 hours, as an index run sends one batch at a time; a query is 50 tokens or fewer, about $0.15 a month at 10,000 queries a day. A query's embedding took 0.33 s at the median and 1.25 s at the 95th percentile from one home network, against tens of milliseconds locally, so a query's vector is kept in the process for the same query for `EMBEDDINGS_QUERY_CACHE_SECONDS` (600), at most `EMBEDDINGS_QUERY_CACHE_ENTRIES` (2048) queries, the oldest going first; a failed embedding is not kept.

When the provider is down, slow past `EMBEDDINGS_QUERY_TIMEOUT_SECONDS`, or refusing (5xx, 429), queries answer from full text, as above, never as an error; an index run's embed step fails and is retried (12 tries over about four hours), and every version keeps serving what it served. `GET /ready` then reports the embedder as degraded. A vector whose length is not `EMBEDDINGS_DIMENSIONS` is an error and never stored, and an `EMBEDDINGS_REQUEST_DIMENSIONS` other than `EMBEDDINGS_DIMENSIONS` is a production problem. Every embedding call's wall time and failure are counted in the process, by kind (query or document), for `GET /metrics` ([RUNBOOK](ops/RUNBOOK.md#metrics-and-alerts)).

### Switching the embedding model

Vectors of two embedding spaces are never compared. Each version records the space of the generation it serves (`library_versions.embedding_space`: the model, with `@1024` when `EMBEDDINGS_REQUEST_DIMENSIONS=1024`), and `snippets.embedding` holds vectors of any length, so an old generation keeps serving beside a new one. A version whose space is not the configured one answers from full text until a run in the configured space finalizes; then it answers from its new vectors. To move a deployment, say from nomic at 768 to qwen at 1024:

1. Run `context9-server migrate --force` while the old settings are still in place. The migration that added the column labelled the stored vectors with the configured space when they are `EMBEDDINGS_DIMENSIONS` long, else `legacy@<length>`, which no settings match; a deployment that keeps its settings keeps its vector search with no re-embed.
2. On the first switch after upgrading to a release that records spaces, wait until no index run started by the release before is still going: `SELECT count(*) FROM index_runs WHERE finished_at IS NULL AND started_at < '<when the new release started>'` is 0. Such a run staged its snippets without recording a space, so it cannot tell that the settings changed under it: reuse never copies a vector of another length and the search leaves one out, but the batches it embedded before the switch would stay, in the old model, in the generation it serves.
3. Change the `EMBEDDINGS_*` settings of the server, the workers and the scheduler alike, and restart all of them.
4. Run `context9-server library:reembed`. It queues a forced re-index of every served version of an active library whose space is not the configured one, each on its library's queue (`indexing`, or `ondemand` for a library added on demand), and prints how many it queued and about how many snippets they will embed; the workers do the embedding, the command none. A version with a run already is left to that run.
5. Once the queues are idle, run `library:reembed` again; it queues only versions still in another space, such as one whose run had staged under the old settings: that run ends with "the embedding space changed … during the run" rather than mix two spaces in one generation, and its version keeps serving its last generation.

Switching back is the same procedure, and embeds again: a finalized run deletes the generation it replaces.

## Ranking and the eval

`query-docs` fuses a vector and a full-text ranking of the served version's snippets, `RETRIEVAL_CANDIDATES` (100) each, by reciprocal rank fusion (`RETRIEVAL_RRF_K` 60; `RETRIEVAL_VECTOR_WEIGHT` and `RETRIEVAL_FTS_WEIGHT` 1; a candidate count under 1 is taken as 1, and an `RETRIEVAL_RRF_K` under 0 as 0). Release history (`CHANGES.md`, `docs/releases/`, a changelog) scores `RETRIEVAL_HISTORY_WEIGHT` (0.3) times its own unless the question reads as a version question (a version word or any number; [CONTRACT.md](CONTRACT.md#context-text-format) has the rule). A snippet in the requested `language` scores `RETRIEVAL_LANGUAGE_BOOST` (1.15) times its own (1, and 0 or less, are off), and one whose title holds the question's words gains `RETRIEVAL_TITLE_BOOST` (0, off) times the share of its title words the question holds; a section, a document's snippets under one heading, gives at most `RETRIEVAL_PER_SECTION` (1) code snippets and as many prose ones. The answer is packed from the first 30 within the token budget, counted on the text as sent: 5000 tokens, or `tokens` (`GET /api/v2/context` and `query-docs`; 1000 to 20000).

`resolve-library-id` lists a library's Source Reputation from its trust score ([CONTRACT.md](CONTRACT.md#search-result-text-mcp-resolve-library-id)), recomputed after each index run and by the daily `trust-refresh`. After an upgrade that changes the score, run `library:trust` once, or Source Reputation reads Unknown (or the old score) until then. The repository's age, one of its inputs, is read at a library's next index run and counts as neutral until then (`library:reindex` reads it now).

The defaults come from the retrieval eval ([docs/eval/README.md](eval/README.md)): `eval:run` asks 127 questions over 12 libraries pinned to tags, against a Postgres and an Ollama of its own, and scores hit@k, MRR, token waste and latency; `--set key=value` tries another value, `scripts/eval-sweep.sh` a range. [docs/eval/RESULTS.md](eval/RESULTS.md) opens with the baseline (B0), the corpus with django's docs (B1) and the M4 result side by side; below it every change has a row with its numbers before and after, its corpus and its command (compare rows of the same corpus only, and trust latency less than quality: other jobs ran beside most runs). [docs/eval/DECISIONS.md](eval/DECISIONS.md) says why the reranker, HNSW and LLM enrichment were dropped and what tuning left unfixed.

## Versions and refresh

```shell
cargo run -- library:version:add /pinojs/pino v9.0.0 --sync           # a tag or branch as a version
cargo run -- library:version:discover /pinojs/pino --limit=3 --sync   # the newest release tags not yet added
cargo run -- library:version:remove /pinojs/pino v9.0.0
cargo run -- library:refresh /pinojs/pino                             # check every version now; --force re-indexes each
cargo run -- library:reindex /pinojs/pino --sync                      # index the default version again, changed or not
```

A git library's default version, `latest`, is indexed from the default branch; every other version from its own tag or branch, and the owner's `previousVersions` adds tags too (see `context9.json` below). A library holds at most `INGEST_MAX_VERSIONS` versions (10, `latest` included) and `INGEST_MAX_LIBRARY_SNIPPETS` snippets (100000) counted across its versions and the generation a run is staging; a run that would pass the snippet cap fails and the served generation keeps serving. A version is listed by `resolve-library-id`, newest first, once its first run has finalized. Websites, llms.txt files and OpenAPI specs have `latest` only.

Release history (changelogs, `docs/releases/` and the like) is cut to its newest sections, `INGEST_HISTORY_SNIPPETS` snippets per library version (40; `0` indexes none). The notes of the three newest feature releases (`docs/releases/5.2.txt` or `v3.0.0.rst`, not `5.2.1.txt`) and upgrade and migration guides are kept whole. Test fixtures and generated files are not indexed unless a `folders` entry in `context9.json` covers them; translated pages are not indexed unless a `folders` entry itself names a translation (`docs/ja`, `i18n/fr/docs`; a parent such as `docs` is not enough). A fixture or generated file is one under `test/fixtures/`, `vendor/`, `_build/` and the like; a translated page is in a folder or file named after a common documentation language (`ar bn da de es fa fr he hi hu id it ja ko nb nl pl pt ru sv th tr uk vi zh`, with a region or script: `docs/ja/`, `README.zh-CN.md`; a folder named plain `id` or `it` is not taken for a language), or written mostly in a non-Latin script. A repository with no English docs keeps its translations, as does one whose root README is mostly in a non-Latin script; a page is left out for its script only while such pages are no more than half. `INGEST_INDEX_TRANSLATIONS=true` indexes them everywhere. A run's warnings count what it left out; a library indexed before this changes at its next new commit, or with `library:reindex`.

A folder that holds an older copy of the docs is a version too: `<base>-v<N>`, `<base>_v<N>` or `<base>.v<N>` (`N`, then optionally `.x` or `.<digits>`) beside a sibling `<base>` folder (`docs-v3` beside `docs`), or Docusaurus' `versioned_docs/version-<X>` beside `docs`. The default version leaves it out. The suffix form counts only when `<base>` is `docs` or `doc` (`api-v2` beside `api` may well be the newer one, and stays), and every run that leaves folders out names them in a warning. For a library the operator added it becomes version `v<N>` (`v<X>`) of the same ref, indexed from that folder alone, newest first within the version cap, and goes again when the folder does; a label that already exists is skipped with a warning, and `library:version:remove` only lasts until the next run. An on-demand library leaves it out and adds no version. `INGEST_VERSIONED_FOLDERS=false` is the rollback switch: the next run of a default version indexes the folders with everything else again and adds no folder versions (the ones already added stay until `library:version:remove`). A library indexed before this changes at its next new commit, or with `library:reindex`.

`query-docs` and `GET /api/v2/context` take `version` as an exact label (`v15.4.3` or `15.4.3`, a branch such as `release/1.x`) or a semver range (`^15.4.3`, `~15.4`, `15`, `v15`), which is served by the highest indexed version in it, else the closest one below it in the same major; anything else is served by `latest`. Until `latest` has finalized, the newest indexed version answers instead. When the served version is not the one asked for, the answer starts with `Note: version ^15.4.3 resolved to v15.4.3.` or `Note: version v14 is not indexed; showing latest.` (or `Note: latest is not indexed; showing v1.0.0.`); `type=json` answers carry `version.served` and `version.status` (`verified`, `resolved` or `fallback`).

The scheduler (`schedule:work`, or `schedule:run` from cron every minute) runs `refresh-due` every 15 minutes. It checks the due versions of active libraries no takedown covers, oldest check first, at most `REFRESH_BATCH` (50) per run and none started after `REFRESH_MAX_SECONDS` (600). A library's default git version is due every 6 hours with at least `REFRESH_HOT_QUERIES` (100) served queries in the last 30 days, every 24 hours with at least `REFRESH_WARM_QUERIES` (10), else weekly; other versions and other sources are due weekly. A check or a run that fails doubles the wait, up to 32 times, and a failed check is reported to the log. A version of an active library whose first run failed (a tag or branch added later) serves nothing yet, so it is retried at the next tick, then every 6 hours with the same backoff. A library whose default version's first run failed is not active yet and is not checked at all: `library:reindex` starts it again, and an on-demand library is retried by the next lookup (see [On-demand libraries](#on-demand-libraries)). A git version is checked with `git ls-remote` and re-indexed only when its ref names a commit other than the served one; another source is fetched again, and a run whose content digest is unchanged ends without a new generation or any embedding, and keeps the version's `lastUpdateDate`. Queries are counted per library and day in `query_stats`, without the query text. A refresh never deletes served documents: a failed run leaves the served generation.

`POST /api/v2/refresh` (with `INGEST_ADMIN_TOKEN`) and a signed GitHub webhook (`POST /api/v2/webhooks/github`, with `INGEST_WEBHOOK_SECRET`) start the same checks; see [CONTRACT.md](CONTRACT.md#refreshing-a-library-ours). A GitHub repository whose owner is named `llmstxt`, `openapi` or `websites` gets the ID `/github.com/{owner}~{name}`, so it cannot take a non-git library's ID.

## Hosting

Two profiles, both behind HTTPS and neither started by this repository:

- **Laravel Cloud**, the hosted path: [docs/ops/LARAVEL-CLOUD.md](ops/LARAVEL-CLOUD.md) gives every setting, and `deploy/cloud.env.example` the variables and secrets. Cloud's proxy sits in front of the app, so leave `TRUSTED_PROXIES` unset there. Embeddings come from OpenRouter.
- **Self-host**: `deploy/compose.prod.yaml` (project `context9-selfhost`) runs Caddy, the server, both queue workers, the scheduler, Postgres and two Ollama instances on one machine of up to 8 GB and 4 CPUs. build the image once with `docker build -t context9:selfhost .`, then `deploy/gen-secrets.sh` writes `deploy/.env.production` (mode 0600, never overwritten); set `C9_HOST` and the GitHub values in it, then `docker compose -p context9-selfhost -f deploy/compose.prod.yaml --env-file deploy/.env.production up -d`. `deploy/check-compose.sh` validates the file without starting anything. Only Caddy publishes ports (80 and 443); `TRUSTED_PROXIES` is Caddy's own fixed address, `172.28.0.2/32`, on the internal `172.28.0.0/24` network (if the host already uses that range, change the subnet, the `ip_range`, Caddy's `ipv4_address` and `TRUSTED_PROXIES` together).

**Alerts.** `ALERT_WEBHOOK_URL` is optional. Without it there is no push notification: `alerts:check` still runs and prints the rules that hold, `/admin/status` still shows the server's state, and `docs/ops/alerts.yml` has the same rules (but `ready_degraded`) for a Prometheus of your own.

**Backups.** Two copies, for two losses ([docs/ops/RESTORE-DRILL.md](ops/RESTORE-DRILL.md)): on Laravel Cloud, point-in-time restore (7 days) is the primary; and `context9-server backup:run`, which the scheduler runs daily at 03:15 UTC when `BACKUP_S3_ENDPOINT` is set, writes a gpg-encrypted `pg_dump` to an S3-compatible bucket you own (`BACKUP_S3_BUCKET`, `BACKUP_S3_ACCESS_KEY_ID`, `BACKUP_S3_SECRET_ACCESS_KEY`, `BACKUP_GPG_PUBLIC_KEY`). `deploy/restore-drill.sh <object> <private-key-file>` proves a dump serves. The self-host compose runs the same command.

**Going live** on Cloud is the owner's checklist, [docs/ops/GO-LIVE.md](ops/GO-LIVE.md); what it costs and holds is [docs/COSTS.md](COSTS.md) (`LIBRARY_CAP` caps the libraries).

## Sources

```shell
cargo run -- library:add pinojs/pino --sync                          # GitHub: owner/name or its URL
cargo run -- library:add https://gitlab.com/owner/name --sync        # GitLab, Bitbucket or any https git host
cargo run -- library:add owner/name --ref v2.0 --sync                # a branch or tag instead of the default branch
cargo run -- library:add --kind llmstxt https://docs.astral.sh/ruff/llms.txt --sync
cargo run -- library:add --kind openapi https://petstore3.swagger.io/api/v3/openapi.json --sync
cargo run -- library:add --kind website https://htmx.org/docs/ --sync
```

`cargo run -- library:seed` adds the libraries of `seed/libraries.json` ([seed/README.md](../seed/README.md); built into the server, `--file` or `SEED_FILE` names another) in list order, as yours, with their docs sites, and queues their runs two at a time, so a worker must be running: `--dry-run` shows first what it would do, `--limit 5` adds five, `--sample 20` takes twenty, each registry's share of them, `--report` says where each stands. It stops `SEED_RESERVE` (40) short of `LIBRARY_CAP`, and may be stopped and run again at any point ([RUNBOOK.md](ops/RUNBOOK.md#seeding)).

A GitHub library's ID is `/owner/name`; on another git host it starts with the host, as `/gitlab.com/owner~name`, so no host can take a GitHub repository's ID. The others are named after their URL: `/llmstxt/docs.astral.sh-ruff`, `/openapi/petstore3.swagger.io-api-v3-openapi.json`, `/websites/htmx.org-docs`. Without `--sync` the run is queued for the worker (`queue:work --queue=indexing,default`; an on-demand library's on `ondemand`). Each run's warnings (skipped pages, config problems, limits reached) are in `index_runs.stats`.

- **Repositories**: Markdown (`.md`, `.markdown`), MDX (imports, exports and JSX tags removed; prose and code kept), Jupyter notebooks (Markdown and code cells), reStructuredText as Sphinx writes it (sections, code blocks, admonitions; build directives dropped), AsciiDoc (`.adoc`, `.asciidoc`, `.asc`: sections, source and literal blocks, admonitions; includes and conditionals are not followed), RDoc (`.rdoc`) and HTML (only under a `folders` entry, as it is usually build output; the main content without navigation, footers or sidebars). Snippets link to the file on the host at the indexed commit. Stars, the default branch, and a description and license the repository doesn't state come from the GitHub, GitLab or Bitbucket API.
- **No docs**: a repository whose only docs are its root README indexes the README and up to 100 files of at most 64 KB under `examples/` or `example/`; `resolve-library-id` adds "(README and examples only)" to its description.
- **llms.txt**: the file (or an `llms-full.txt`) and the Markdown, text and HTML pages it links on its own host.
- **OpenAPI** 3.0 and 3.1, JSON or YAML: for each operation, a snippet with its parameters, request body and responses, a `curl` call and up to two JSON examples. Only `$ref`s inside the spec are followed, and YAML anchors and aliases are refused.
- **Websites**: crawled from the start URL, see below.

### `context9.json`

An owner controls how a repository is indexed with a `context9.json` at its root; a `context7.json` is read when there is none. A bad file or field is a warning, never a failed run. A file that is not a JSON object, is over 64 KB, or was left out of the checkout (a symlink, or over the file size cap) changes nothing on the default branch: the last good config stays in force, with its versions, filters and `disallow`.

| Field | Effect |
| --- | --- |
| `projectTitle`, `description` | the library's title and description |
| `docsUrl` | the project's documentation site: an `https` URL of a named host on the default port, without credentials or a fragment, at most 500 characters (`library:add --docs-url` sets it for a library; this field wins). A last path segment without a file extension gets a trailing `/`, as the crawl stays in the URL's directory. See [Docs sites](#docs-sites) |
| `folders` | index only these folders or globs (and HTML only there) |
| `excludeFolders`, `excludeFiles` | leave these out; they win over `folders`. `.git`, `.github`, `node_modules`, `vendor`, `target`, `dist` and `__pycache__` are always left out |
| `disallow: true` | the library's documents are deleted and it is no longer served; once the owner removes it, the next default run indexes every version again |
| `redirect: "/owner/name"` | queries are answered from that library, with a note that it moved |
| `rules` | stored (at most 20, each at most 500 characters, control characters removed); not yet shown to agents |
| `previousVersions: [{"tag": "v1.2.0"}]` | on the default branch of a library the operator added (an on-demand one only warns): each tag the repository has becomes a version, indexed from the tag (within the version cap); a tag dropped from the list is removed again. A tag's own `context9.json` only filters that tag's files |
| `branch` | warned about; the default branch is indexed |

### Docs sites

A repository whose own docs are thin (fewer than `DOCS_SITE_THIN_FILES` documentation files besides READMEs, licences, changelogs and the examples, or under `DOCS_SITE_THIN_BYTES` of them) gets its declared site indexed beside them: `context9.json` `docsUrl`, else the URL `library:add --docs-url` set. Only for a library the operator added (never on-demand), and only in its default version. The site is crawled as a website is ([Crawling](#crawling): same host, the URL's directory, robots.txt), within `DOCS_SITE_MAX_PAGES` plus one requests: sitemaps count against it, so a sitemap index with several children leaves fewer for pages. Its pages are documents named `site/<path>.html`, and their snippets link to the page. They count against the library's file and byte caps: a run over `INGEST_MAX_FILES` fails, and a site past the bytes left is cut. Its pages also stop at `INGEST_MAX_LIBRARY_SNIPPETS`, with a warning, after the repository's docs are staged. A repository whose config says `disallow` or `redirect`s elsewhere is not crawled. A site that cannot be crawled (dead, disallowed, a private address) is a warning, and the repository's docs are indexed as before. The site is read again only when the repository is: at its next new commit, or with `library:reindex`. `DOCS_SITE_MAX_PAGES=0` crawls none, except for a library switched on with `library:docs-site <slug> --enable --licence "<note>"` ([DOCS-SITE.md](m6/DOCS-SITE.md#one-library-at-a-time-m7)). The site's licence is not checked ([SECURITY-MODEL.md](SECURITY-MODEL.md#accepted-risks), R7).

### Limits

| Setting | Default | Limits |
| --- | --- | --- |
| `INGEST_CLONE_TIMEOUT_SECONDS` | `120` | each git command |
| `INGEST_MAX_CLONE_BYTES` | `200000000` | what a clone may transfer and write |
| `INGEST_MAX_FILES` | `2000` | documentation files of a library (a repository with more keeps the best, see [Past the caps](#past-the-caps); a crawl makes no more requests than it) |
| `INGEST_MAX_FILE_BYTES` | `1000000` | one file or page (bigger files are skipped) |
| `INGEST_MAX_TOTAL_BYTES` | `50000000` | the bytes of a library's files (a repository with more keeps the best that fit) or pages (a crawl stops) |
| `INGEST_MAX_SPEC_BYTES` | `5000000` | an OpenAPI spec |
| `INGEST_HTTP_TIMEOUT_SECONDS` | `15` | each HTTP request, per redirect hop |
| `INGEST_MAX_REDIRECTS` | `5` | redirects per request |
| `INGEST_CRAWL_MAX_PAGES` | `200` | requests per llms.txt or website run, sitemaps included |
| `INGEST_CRAWL_MAX_DEPTH` | `3` | links followed from a website's start page |
| `INGEST_CRAWL_MAX_SECONDS` | `300` | a crawl, checked before each request and between a page's links |
| `INGEST_CRAWL_DELAY_MS` | `500` | the pause between two requests to a site |
| `DOCS_SITE_THIN_FILES` | `8` | a repository with fewer doc files than this gets its docs site too |
| `DOCS_SITE_THIN_BYTES` | `60000` | the same, for their bytes |
| `DOCS_SITE_MAX_PAGES` | `120` | requests to a docs site, less one: its pages and any further sitemaps; `0` crawls none but switched-on libraries |
| `DOCS_SITE_LIBRARY_PAGES` | `120` | the pages of a switched-on library's site while `DOCS_SITE_MAX_PAGES=0` |

### Past the caps

A repository with more documentation than `INGEST_MAX_FILES` or `INGEST_MAX_TOTAL_BYTES` allows is not refused. Files are taken until the next would pass a cap: the root README, then files under a `docs`, `doc`, `documentation`, `guide`, `guides` or `manual` directory, then other READMEs, then the rest, each by depth then path; release history comes after all of these, newest first. The run warns `kept {n} of {m} documentation files; left out the rest by depth` with the three top-level folders that lost the most. A docs site's pages are not selected: a run they take past a cap fails.

Every HTTP fetch is https only, to public addresses only (checked again on every redirect), with its body cut off at the cap; git is https only too and follows no redirects. Both connect to the address that was checked, git through `http.curloptResolve`. Snippets are cut to about 4000 tokens. `INGEST_ALLOW_LOCAL=true` permits `file://` repositories and private hosts for tests and demos.

### Crawling

A website is crawled breadth first from its start URL, as `context9bot`. Its `robots.txt` is honored (the group for `context9bot`, else `*`; the longest matching rule wins, `Allow` on a tie; `*` and `$` patterns, at most 200 `*` across the rules kept). A `robots.txt` that is missing (any 4xx) allows everything; a 5xx or no answer stops the crawl until the step's next try, and the run fails once its tries are spent. A start URL or first page the network does not answer (a DNS lookup, a connection, a timeout, a 5xx, 408 or 429) is tried again the same way; one that is refused (a private address, another 4xx, too large) fails the run at once. A `Crawl-delay` is honored up to 10 seconds. The start URL is crawled along with the pages of the sitemaps its `robots.txt` lists on the same host (else `/sitemap.xml`, one level of sitemap index); each sitemap is read once, as a request within the crawl's budget and delay, until the page cap is queued. Only pages in the start URL's directory are visited: same scheme, host and port, no query string, no images, archives, scripts or styles. A page that redirects off the site, out of the start URL's directory or to a page `robots.txt` disallows is skipped. HTML and Markdown pages are kept.

### Adding repositories over HTTP

With `INGEST_ADMIN_TOKEN` set, `POST /api/v2/add/repo/{github,gitlab,bitbucket,git}` adds a repository and queues it for the operator holding the token; see [CONTRACT.md](CONTRACT.md#adding-a-repository-ours).

### On-demand libraries

With `ONDEMAND_ENABLED=true` (`.env.example` sets it; unset, every unknown library stays a plain not found), an agent asking for a library nobody added gets it indexed: `resolve-library-id` looks the name up in the package registries, and `query-docs` reads an unknown `/owner/name` as a GitHub repository. [CONTRACT.md](CONTRACT.md#unknown-libraries-on-demand) has what each tool and route answers meanwhile. The lookup runs inside the call, bounded by `ONDEMAND_RESOLVE_SECONDS` (6); the clone, parse and embedding run in a queue worker, so on-demand needs the whole stack (`scripts/stack.sh up`, or the compose profile `app`). Every run of an on-demand library (its first, a retry, a refresh) goes on the `ondemand` queue, worked one at a time by its own worker, so lookups never hold or queue in front of the operator's `indexing` runs. Without that worker a library stays "being indexed" and answers that the indexer is not running once neither it nor any on-demand run has moved for three times `ONDEMAND_STALE_MINUTES`; a run moves each time its embedding saves a batch, so a long one, and the versions waiting behind it, stay pending.

The gates, cheapest first: the name's shape; a library already on its way (reporting its state costs nothing, so polling is free); what earlier lookups found, a name nothing knows for `ONDEMAND_MISS_TTL_MINUTES` (60), the library a name stands for or its refusal for `ONDEMAND_NAME_TTL_HOURS` (24) before the name is looked up again, and an ID's refusal for `ONDEMAND_REJECT_TTL_HOURS` (24), all of it forgotten at once when `ONDEMAND_HOSTS`, `ONDEMAND_DENY`, `ONDEMAND_ALLOW`, `ONDEMAND_MIN_STARS_SEARCH` or `ONDEMAND_TRUSTED_OWNERS` changes (their hash is in the remembered key); at most `ONDEMAND_MAX_PENDING` (20) on-demand first runs queued or indexing, so a full queue costs no quota; `ONDEMAND_PER_IP_PER_HOUR` (10) lookups an hour per client network (an IPv6 `/48` is one network), or `ONDEMAND_PER_KEY_PER_HOUR` (30) per API key in its place, and `ONDEMAND_GLOBAL_PER_HOUR` (60) and `ONDEMAND_GLOBAL_PER_DAY` (30) in all, which no number of keys lifts; then the registries, the operator's policy and the GitHub API. A lookup that finds nothing while a registry or the GitHub API did not answer (a rate limit, a 5xx, a timeout, DNS) remembers nothing and is answered as a full queue is, to try again in `ONDEMAND_ETA_SECONDS`: only registries that all answered, with nothing that is the library, make a name nothing knows. Only a source that passes all of them becomes a library (`libraries.origin = 'on_demand'`) with one queued run, the cap checked again under one lock as it is queued. A failed first run started again passes the same cap and quota. `ONDEMAND_ETA_SECONDS` (90) is the wait the first answer names.

An on-demand library indexes its default branch only: the lookup paid for one run, so the owner's `previousVersions` is warned about and not applied, and `projectTitle` is not used as its title (the title is the repository's name). `library:version:add` adds a version to it as to any library.

The run is bounded too: an on-demand library holds at most `ONDEMAND_MAX_SNIPPETS` (5000) snippets across its versions, `ONDEMAND_MAX_FILES` (500) documentation files and `ONDEMAND_MAX_BYTES` (20000000) bytes of them, or the `INGEST_MAX_LIBRARY_SNIPPETS`, `INGEST_MAX_FILES` and `INGEST_MAX_TOTAL_BYTES` cap where that is smaller. A repository past the files or bytes cap is indexed from the best files that fit ([Past the caps](#past-the-caps)). The snippets are counted before each file's are stored, so a run over that cap fails at once, without another try, with `over the limit of …`, nothing staged and nothing embedded. A crawl (an llms.txt, a website) makes no more requests than the files cap and stops at the page that would pass the bytes cap, then indexes what it has, as an operator's crawl does at its caps. A first run over one withdraws the library, which then answers as rejected with that reason and is not started again by a lookup; a served library's run over one fails and what is served stays. To index such a library anyway, an operator makes it their own: `library:adopt /owner/name` for a served one, which keeps its versions and indexes the default one again under the operator's caps (or `library:remove` and then `library:add`, the only way for a withdrawn one).

An on-demand library needs an OSI-approved licence: the repository's licence file at its root (`LICENSE`, `COPYING`, `LICENSE-MIT`, `MIT-LICENSE.txt` and the like, in any case), else the host's SPDX id, must be one context9 indexes. A licence named that context9 does not index disallows the library, and so does finding none on a first run whose metadata call answered; as for a cap, only `library:remove` and `library:add` index it then, which is how a library whose licence is fixed later comes back. When the metadata call fails, the licence found last stands; a run that still has none fails, keeps what is served, and the next run looks again. Operator-added libraries are not checked. Before a GitHub repository is cloned, its API record refuses it if it is private (`the repository is not public`, which only a token with scopes can see), archived, 5 GB or more (`the repository is 5 GB or more`), has fewer stars than `ONDEMAND_MIN_STARS_SEARCH` when it came from an `/owner/name` ID, or GitHub names a licence that would fail. GitHub's size counts the whole history, which a depth-1 clone does not fetch, so below 5 GB the size is left to the clone's own cap, `INGEST_MAX_CLONE_BYTES`. A failed first run is started again by the first lookup `ONDEMAND_RETRY_MINUTES` (60) after the failure. The scheduler runs `ondemand-requeue` every five minutes, which starts again a run lost on the way (queued or indexing, unchanged for `ONDEMAND_STALE_MINUTES` (15), and no live workflow run), and `workflow:recover`, which wakes a run whose queue job was lost. `workflow:recover` runs only while nothing waits on the `indexing` or the `ondemand` queue: a run overdue behind a busy queue still has its job, and recovering it would add a second advance that never goes away.

Operator controls:

- `ONDEMAND_ENABLED` turns it all off.
- `LIBRARY_CAP` (0, none) stops lookups from adding a library once the server holds that many (disallowed and moved ones do not count, nor does one whose first run failed: its retry takes a place again), and approvals once it holds that many besides on-demand ones; operators can still add libraries. `ONDEMAND_LIBRARY_CAP` (100, 0 for none) is the on-demand libraries' own share: those a lookup or a registry-named submission added and no operator approved. `context9_libraries` is the gauge. [COSTS.md](COSTS.md) says what each Cloud plan holds.
- `ONDEMAND_HOSTS` (`github.com,gitlab.com,bitbucket.org`) lists the git hosts an on-demand repository may be on. An `/owner/name` ID and a GitHub search hit are on github.com, so leaving it out refuses them too.
- `ONDEMAND_DENY` and `ONDEMAND_ALLOW` are comma-separated globs over library IDs (`/acme/*`), case-insensitive. A non-empty allow list admits only its matches, and a refused ID answers `it is not allowed on this server`.
- `ONDEMAND_MIN_STARS_SEARCH` (100) is the stars every repository found on demand needs: the one the registries name, a GitHub search hit when no registry knows the name, and the one an `/owner/name` ID names. On the recorded registry answers (`eval/resolve.json`) every floor from 50 to 300 resolves all 49 names right; 10 gives `selenium` to a 20-star Ruby gem.
- `ONDEMAND_LLMSTXT` (`false`) lets a lookup index the `/llms.txt` of a registry's homepage when no repository is found. It stays off on a public server: an llms.txt has no licence to check and may be on any host; such a source is added by an operator (`library:add --kind llmstxt`).
- `ONDEMAND_TRUSTED_OWNERS` (empty) lists GitHub owners, comma-separated and case aside, whose repositories need none of those stars, for an owner whose new packages have none yet. It skips the floor only: a registry still has to name the repository (or the caller its `/owner/name` ID), a starred repository another registry names still wins without a clear lead, a GitHub search hit still needs the stars, and the licence, archive, size and policy checks still apply: a repository the GitHub API could not be asked about is tried again later, never taken unchecked. List only owners you control or watch, as a renamed or deleted account frees its name for anyone. The library is recorded as found by a registry or its ID, never as an operator's, so its Source Reputation is what its stars and age make it. To add one library without any floor, an operator runs `library:add owner/name`, which records it as the operator's.
- A found repository URL must be plain https on a host name: one with a port, an IP address or user info is refused.
- `library:remove` takes out anything already added.

### GitHub token

On-demand lookups ask the GitHub API to weigh, search and check repositories. Without `GITHUB_TOKEN` the API allows 60 requests an hour per server address; with a token, 5,000 an hour per token (each answer's `x-ratelimit-remaining` header says what is left). A name several registries know costs about 3 calls, one per repository they name. A lookup the API could not answer (out of requests, a 5xx, a timeout) is `Busy`: the caller is told to try again (`503 busy`) and nothing is remembered, so a name is never stored as unknown because GitHub was out of requests (`393a85a`). The token is sent only to `api.github.com`.

Give it **no scopes** (public repositories only): a scoped token lets `precheck` see private repositories its owner can read, which it then refuses as not public. In production (`APP_ENV=production`) with `ONDEMAND_ENABLED=true`, an empty `GITHUB_TOKEN` stops the server, the workers and the scheduler from starting.

### Production checks

`context9-server config:check` (`laravel config:check` while developing) lists what makes the environment unsafe to host, one line per problem naming its variable, and exits 1 while it lists anything: an empty `APP_KEY`; `APP_DEBUG=true`; the example's `password` in `DATABASE_URL`; an empty `GITHUB_TOKEN` or `TRUSTED_PROXIES` while `ONDEMAND_ENABLED=true` (without a trusted proxy every caller arrives with Caddy's address and shares one quota); a `TRUSTED_PROXIES` entry that is not an address or CIDR, `*` among them (a caller that reaches the server without Caddy would choose its own address); an `INGEST_ADMIN_TOKEN` or `METRICS_TOKEN` shorter than 32 characters; `SESSION_SECURE_COOKIE=false`; an `APP_URL` that is not `https://`; an `https://` `EMBEDDINGS_URL` or `EMBEDDINGS_QUERY_URL` with an empty `EMBEDDINGS_API_KEY`; an `EMBEDDINGS_REQUEST_DIMENSIONS` other than `EMBEDDINGS_DIMENSIONS`. It also lists `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET` when they are not both set, which stops nothing from starting. With `APP_ENV=production`, the server, `queue:work`, `schedule:work` and `schedule:run` print the problems and refuse to start while there is any; other commands, `migrate` and `config:check` among them, run. A `local` or `testing` environment is never refused.

### Feedback

With `FEEDBACK_ENABLED=true`, agents may rate the docs they were served, through `POST /api/v2/feedback` (what upstream's client sends with its experimental tools on) or context9's own MCP tool `submit-docs-feedback`; [CONTRACT.md](CONTRACT.md#feedback) has the fields and answers. A network may send `FEEDBACK_PER_LIBRARY_PER_NETWORK_PER_DAY` (3) ratings of one library and `FEEDBACK_PER_NETWORK_PER_DAY` (50) in all a day, where an IPv4 address is a network, and so are an IPv6 /64 and the /48 around it (a /48 is one site's, and holds 65,536 /64s); the route is also throttled per minute, as below. Ratings feed the trust score behind Source Reputation once a library has five, at most three per network counted (an IPv6 /48 as one network), and are worth a third of the point an owner can move. `laravel feedback:list` shows them newest first (`--library /owner/name`, `--max-score 2`, `--since 7d`, `--limit 20`).

### Caller limits

`GET /api/v2/libs/search`, `GET /api/v2/context`, `POST /api/v2/feedback` and `POST /mcp` each take `LIMIT_ANON_PER_MINUTE` (60) calls a minute per client network (an IPv4 address or an IPv6 /48) without a key, and `LIMIT_KEY_PER_MINUTE` (600) per key with one; a call with a refused `ctx9sk-` key counts against its network. On-demand lookups are counted apart: `ONDEMAND_PER_IP_PER_HOUR` (10) per network or `ONDEMAND_PER_KEY_PER_HOUR` (30) per key, and `ONDEMAND_GLOBAL_PER_HOUR` (60) and `ONDEMAND_GLOBAL_PER_DAY` (30) for everyone. `GET` and `POST /api/v2/submissions` take only a key, and count against it at `LIMIT_KEY_PER_MINUTE` in a bucket of their own. `LIMIT_SUBMISSIONS_PER_DAY` (5) counts the GitHub account's submissions ([below](#submitting-a-library)) and `LIMIT_REPORTS_PER_DAY` (5) their reports ([Moderation](#moderation)), within everyone's 500 a day. [CONTRACT.md](CONTRACT.md#limits) has what a caller sees.

### Submitting a library

A signed-in user whose GitHub account is 30 days old submits a repository with their API key: `POST /api/v2/submissions` with `{"repoUrl": "https://github.com/owner/name"}` (at most 300 characters; `owner/name`, `git@github.com:owner/name.git`, a `.git` suffix and a `/tree/…` path name the same repository), and `GET /api/v2/submissions` lists their last 50, newest first; [CONTRACT.md](CONTRACT.md#submissions-ours) has the answers. On the website, the form at `/submit` does the same with the user's session, says how many of the day's submissions are left, and goes back with the answer as its notice; the account page lists them. A submission is checked by on-demand's own code, and nothing is cloned in the request: it answers once the registries (within half of `ONDEMAND_RESOLVE_SECONDS`) and the GitHub API (within `INGEST_HTTP_TIMEOUT_SECONDS`) have. The operator's policy (`ONDEMAND_HOSTS`, `ONDEMAND_DENY`, `ONDEMAND_ALLOW`) refuses first, before any request.

- A GitHub repository that a package registry names as a package's (asked for the repository's name and for `owner/name`) is queued exactly as an on-demand lookup of it would be: it spends the on-demand quota (`ONDEMAND_MAX_PENDING`, the key's `ONDEMAND_PER_KEY_PER_HOUR`, `ONDEMAND_GLOBAL_PER_HOUR` and `ONDEMAND_GLOBAL_PER_DAY`, so no number of accounts lifts them), needs the star floor, runs on the `ondemand` queue, and the library is recorded as found by a registry. One that fails only the star floor waits for review, as approval waives the floor.
- Any other GitHub repository (no registry names it, or `ONDEMAND_ENABLED` is off) is checked by the GitHub API as a lookup is, without the star floor (licence, private, archived, 5 GB), and waits as `pending_review` for an operator.
- A repository on another host goes to review unchecked, as only GitHub's API is asked. Approving it asks nothing of its host either (the operator's policy and a takedown are checked), so its licence and caps are first checked by its first run, which withdraws it if they fail.

A library already there, an open submission of the repository (`queued`, `pending_review` or `approved`; one per library ID), or its rejection in the last 30 days (from the operator's review, when there was one) answers at once and costs nothing. A queued submission whose library was removed since is closed as `failed` and the repository is checked again. Only refusals of the repository itself (its licence, size, visibility or state) are kept for 30 days; a policy refusal and `the repository does not exist or is not public` are not, as the settings or the repository may change. Anything that reaches the checks spends one of the GitHub account's `LIMIT_SUBMISSIONS_PER_DAY` (5), whatever it is then answered, a busy GitHub API included; the count is the GitHub account's, so deleting the account and signing in again lifts nothing. It refills steadily (a token bucket), as the daily on-demand cap does, so after a quiet day the first 24 hours may take up to about twice that. At most 200 submissions wait for review; past them, a submission is answered `503 busy` before any check, as is one that finds `ONDEMAND_MAX_PENDING` reached or the GitHub API not answering, and nothing is kept. The list shows a queued submission as its library stands: `indexed` once served, `failed` with the reason when its first run failed or it was removed, `rejected` when it was withdrawn. A submission keeps the submitter's user id only, which becomes empty when the account is deleted, and nothing about the caller's address.

| Test (`tests/submissions.rs`) | Rule |
| --- | --- |
| `a_registry_named_repo_is_queued_like_an_on_demand_lookup` | a GitHub repository a registry names becomes an on-demand library found by a registry, with one run on the `ondemand` queue, and the submission is `queued` with its library |
| `a_named_repo_spends_the_on_demand_quota` | that submission spends on-demand's quota: past `ONDEMAND_GLOBAL_PER_HOUR` it is `429`, and nothing is registered or kept |
| `a_named_repo_below_the_star_floor_waits_for_the_operator` | a named repository short of the star floor only waits as `pending_review` |
| `an_unnamed_repo_waits_for_the_operator` | a repository no registry names waits as `pending_review`, below the star floor too; no library, no run |
| `a_named_repo_off_github_waits_for_the_operator` | a repository off GitHub waits for review even when a registry names it |
| `with_on_demand_off_a_named_repo_waits_for_the_operator` | with `ONDEMAND_ENABLED` off, every repository waits for review |
| `a_private_repo_is_rejected_with_the_same_text_as_on_demand` | a private repository is refused with on-demand's `the repository is not public`; one GitHub does not show is `the repository does not exist or is not public`, and is not kept |
| `a_non_osi_licence_is_rejected` | a licence GitHub names that context9 does not index is refused, and the rejection is kept |
| `an_unallowed_host_is_rejected` | a host outside `ONDEMAND_HOSTS` is `it is not allowed on this server`, before any request, and is not kept |
| `a_5gb_repo_is_rejected_before_any_clone` | a repository of 5 GB or more is refused from its API record; nothing is registered, queued or run |
| `a_duplicate_of_an_existing_library_answers_existing` | a repository a library already has answers `200 existing`, without a request or a row |
| `a_duplicate_open_submission_answers_the_same_row` | a repository with an open submission answers that submission's state, without a request or a second row |
| `a_rejected_repo_is_not_retried_for_30_days` | a rejected repository answers the stored reason for 30 days without a request, and is checked again after |
| `a_queued_repo_whose_library_was_removed_is_checked_again` | after `library:remove`, the queued submission is closed as `failed` and a new one is checked and queued again |
| `the_free_answers_spend_no_quota` | an existing library, an open submission and a kept refusal spend none of the day's submissions |
| `five_a_day_per_user` | the sixth submission of a GitHub account's day is `429` with `Retry-After`; another account's is not |
| `the_daily_quota_follows_the_github_account` | a deleted account signing in again has its GitHub account's day spent, and its old submissions keep no user |
| `a_github_account_younger_than_30_days_cannot_submit` | `submit` refuses an account younger than 30 days, before any request |
| `an_anonymous_submit_is_401` | no key (or another service's bearer token) is `401 unauthorized` with `WWW-Authenticate: Bearer`, before any request |
| `the_global_pending_review_queue_is_capped_at_200` | with 200 waiting for review, a submission is `503 busy` with `Retry-After`, before any request |
| `the_submit_never_runs_a_clone_inline` | a queued and a pending submission each answer within the resolve timeout, and no process runs |
| `an_unreadable_or_overlong_url_is_refused` | a `repoUrl` over 300 characters is a `422` validation error, and one that names no repository is refused; neither is kept |
| `the_list_is_the_callers_own_newest_first` | the list holds the caller's own submissions only, the newest 50 |
| `the_list_shows_a_queued_repo_as_its_library_stands` | a queued submission lists as `indexed` once its library is served, `failed` with the reason when its first run failed or the library was removed, and `rejected` when it was withdrawn |

### Moderation

An operator is a GitHub account whose numeric id is in `OPERATOR_GITHUB_IDS` (comma-separated), signed in to the website; the list is read on every request, so taking an id off it and restarting ends that operator's access at their next request. Operators approve or reject a submission waiting for review, disallow a library (its documents go at once, it answers the reason, and every run of it fails until `library:remove`), or take one down at its owner's request (its ID and repository URL are never indexed again), each with a reason, at `/admin/…` ([SECURITY-MODEL](SECURITY-MODEL.md#moderation) lists the routes and what each does, and [TAKEDOWN](TAKEDOWN.md) is the policy shown to owners). Approval runs the checks again without the star floor and queues the repository on `ondemand` as an on-demand library found by a search. `GET /admin/reports` lists the newest reports, which a key's holder sends with `POST /api/v2/reports` ([CONTRACT](CONTRACT.md#reports-ours)) and a signed-in user from a library's page. The website's `/admin/queue` holds all of it, with a form for each action, and `/admin/status` the server's work: the queues, the runs, the failed ones of the last 24 hours, GitHub's calls left, whether queries are shed, and the readiness checks; a guest sent to log in from either comes back to it.

Every snippet's title, description, content and code, each document's title and the library description are screened as they are stored: control characters (but newlines and tabs), zero-width characters and bidirectional overrides are removed, and text aimed at agents (`ignore previous instructions`, `system prompt`, `you are now`, `<|im_start|>`, tool-call tags, `curl … | sh`) is kept and counted per library and kind in `library_flags`, the default version's as served, for the operator to look at.

### Known limits

- Git doesn't follow redirects (`http.followRedirects=false`), so a renamed GitHub repository must be added by its current URL.
- The clone byte cap is polled every 200 ms and checked again after the clone, so a very fast transfer can overshoot the cap before git is stopped, but the clone then still fails.
- Crawls are sequential, stay on one origin and skip URLs with query strings; sites rendered by JavaScript are not supported.
- `context9.json`'s `branch` is warned about and not applied, and `rules` are stored but not shown to agents yet.
- Nested GitLab subgroups and docs extracted from code comments are not supported. Textile, Org, POD and wiki files are not read: a run counts them in its `skipped_formats` stats and warns when there are more than five. A `.txt` file is read, as reStructuredText, only under a Sphinx docs root (as Django's are): a `conf.py` whose `source_suffix` names `.txt` (one at the repository's root counts for `docs/`, `doc/` and a directory holding an `index.txt` or `contents.txt`, not for the whole tree), or an `index.txt` or `contents.txt` in `docs/` or `doc/` that reads as reST; anywhere else it is not indexed.
- The language boost is unmeasured, as no eval question names a language; one `UPDATE` per embedded snippet (review #17) is left as it was.
- Refresh checks run one at a time, and a tag version is checked weekly although tags rarely move.
- Every registry is asked for every name, and every repository they name needs `ONDEMAND_MIN_STARS_SEARCH` stars (but a trusted owner's), even when only one registry knows the name; stars a host did not give (a GitHub API out of requests, or Bitbucket, which has none) count as 0. Of those left, the one with at least twice the runner-up's stars wins. Ones whose repository name is the asked name are weighed alone, unless another has ten times the stars of the best of them: `regex` is rust-lang/regex, not GraalVM's 5-times-starred monorepo, but `torch` is pytorch/pytorch, not a Ruby gem named Torch. Anything closer answers nothing (`jwt`, a different library in every ecosystem), so ask for the library by ID instead: a wrong library is worse than none. Maven groups anyone can claim (`io.github.<user>` and the like) answer a bare name only when no other group has it. Weighing the repositories costs one GitHub API call each, against the 60 an hour allowed without `GITHUB_TOKEN`. Package downloads are not compared: the registries count them differently and PyPI gives none.
- The scheduler does not check a disallowed or moved library: once the owner allows it again, a webhook push or `library:refresh` brings it back.
- Embedding reuse needs a live snippet with the same text and embedding space: removing a library discards its vectors, and rows indexed before M3 are embedded once more.
