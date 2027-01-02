# context9

[![M8ven Score](https://m8ven.ai/badge/mcp/riseno-context9-esufen?v=16842e6c417c83b63b04b58d57493fb5)](https://m8ven.ai/mcp/riseno-context9-esufen?s=readme)
[![M8ven Score](https://m8ven.ai/badge/mcp/riseno/context9)](https://m8ven.ai/mcp/riseno/context9?s=readme)

context9 gives AI coding agents up-to-date documentation for open-source libraries. It indexes the docs of public git repositories (Markdown, MDX, Jupyter notebooks, reStructuredText, AsciiDoc, RDoc, HTML), `llms.txt` files, OpenAPI specs and documentation websites, and serves them over MCP (`resolve-library-id`, `query-docs`) and an HTTP API that is compatible with the Context7 API. It is free, MIT licensed, and you can host it yourself. It is built on Laravel for Rust with Postgres and pgvector.

**Status:** young. There is no tagged release yet.

## Use it

context9 is self-hosted: there is no public server, so run your own with [Self-host in five minutes](#self-host-in-five-minutes). The examples below use `https://context9.example.com` as a placeholder for your server's address (on your own machine that is `http://127.0.0.1:8000`).

Anonymous callers get 60 calls a minute per route and network; every answer says how many are left in `X-RateLimit-Remaining`. A free API key (log in with GitHub on your server's site) raises that to 600 and is sent as `Authorization: Bearer ctx9sk-…`.

## Connect an MCP client

Over HTTP, for example with Claude Code:

```shell
claude mcp add --transport http context9 https://context9.example.com/mcp
```

or in the `.mcp.json` of Claude Code or VS Code (other clients spell it differently; Gemini CLI takes `url` to mean SSE, so it needs `httpUrl` instead):

```json
{
  "mcpServers": {
    "context9": { "type": "http", "url": "https://context9.example.com/mcp" }
  }
}
```

Over stdio, with the `context9` binary (`cargo install --path crates/context9-cli --locked` from a clone; it forwards to the API):

```json
{
  "mcpServers": {
    "context9": {
      "command": "context9",
      "args": ["mcp"],
      "env": { "CONTEXT9_API_URL": "https://context9.example.com/api" }
    }
  }
}
```

Cursor takes `{ "url": ... }` under `mcpServers`, Gemini CLI `{ "httpUrl": ... }`, Codex `url = ...` under `[mcp_servers.context9]` in `config.toml`; any other client that speaks Streamable HTTP or stdio works the same way. Then ask your agent something like "use context9 to show me how to redact fields in pino".

## The Context7-compatible API

Find a library:

```shell
curl 'https://context9.example.com/api/v2/libs/search?libraryName=pino&query=redact+sensitive+fields'
```

```json
{"results":[{"id":"/pinojs/pino","title":"pino","description":"🌲 super fast, all natural json logger","branch":"main","lastUpdateDate":"2026-12-25T19:32:08.972Z","state":"finalized","totalTokens":46213,"totalSnippets":457,"stars":18340,"trustScore":9.032887966520343,"versions":[]}],"searchFilterApplied":false}
```

Ask it a question:

```shell
curl 'https://context9.example.com/api/v2/context?libraryId=/pinojs/pino&query=redact+sensitive+fields'
```

The answer is plain text, one snippet after another (`type=json` for JSON). An excerpt:

```text
### Redaction

Source: https://github.com/pinojs/pino/blob/1cb7c3aeab6883cfa5b7ecdfc1cff6ecd590da40/docs/redaction.md#redaction

To redact sensitive information, supply paths to keys that hold sensitive data using the `redact` option. Note that paths that contain hyphens need to use brackets to access the hyphenated property:
```

`/v2/context` answers `text/plain` (add `type=json` for JSON, `language` and `version` to narrow it); anonymous callers are limited to `LIMIT_ANON_PER_MINUTE` requests a minute, key holders to `LIMIT_KEY_PER_MINUTE`. Existing Context7 clients work against context9 by setting their API base URL, for example `CONTEXT7_API_URL=https://context9.example.com/api`.

## Add a library

- **On demand.** Where the server has it turned on, asking for a library nobody has added (by name in `resolve-library-id`, or by `/owner/name` in `query-docs`) queues it for indexing, and the answer says to ask again. It needs a public repository under an OSI-approved licence with at least 100 stars.
- **Submit.** Log in with GitHub and use [/submit](https://context9.example.com/submit), or `POST /api/v2/submissions` with your API key. Your GitHub account must be 30 days old. A repository no package registry names waits for an operator's review.
- **On your own server**, `context9-server library:add owner/name --sync` adds any source: `--docs-url` also indexes the project's documentation site beside its repository.

Project owners control what is indexed with [`context9.json`](#context9json), and can have a library removed by opening an issue on this repository or using "Report a vulnerability" on its Security tab, naming the library ID (such as `/owner/name`) and showing that they speak for the repository. A removed library is never indexed again.

### `context9.json`

A `context9.json` at a repository's root (a `context7.json` is read when there is none) sets how it is indexed. A bad file or field is a warning, never a failed run.

| Field | Effect |
| --- | --- |
| `projectTitle`, `description` | the library's title and description |
| `docsUrl` | the project's documentation site (an `https` URL), crawled beside the repository when its own docs are thin |
| `folders` | index only these folders or globs |
| `excludeFolders`, `excludeFiles` | leave these out; they win over `folders` |
| `disallow: true` | the library is deleted and no longer served |
| `redirect: "/owner/name"` | queries are answered from that library, with a note that it moved |
| `previousVersions: [{"tag": "v1.2.0"}]` | each tag the repository has becomes a version |

## Self-host in five minutes

You need Docker with Compose. On a 2-CPU Docker engine with the base images already downloaded, the first build took about 4 minutes and indexing the example library about 3.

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

This is the local setup: it listens on `127.0.0.1` only and uses a development database password. To serve others over HTTPS, use `deploy/compose.prod.yaml` (run `deploy/gen-secrets.sh` to write `deploy/.env.production`; set `C9_HOST` and the GitHub values in it, then `docker compose -p context9-selfhost -f deploy/compose.prod.yaml --env-file deploy/.env.production up -d`). Only Caddy publishes ports (80 and 443).

## Configuration

Settings are environment variables, each described in [`.env.example`](.env.example). Common ones:

- **Embeddings.** The default is Ollama serving `nomic-embed-text` (768 dimensions), local and free. For a hosted model set `EMBEDDINGS_URL`, `EMBEDDINGS_MODEL`, `EMBEDDINGS_DIMENSIONS`, `EMBEDDINGS_REQUEST_DIMENSIONS` and `EMBEDDINGS_API_KEY` (OpenRouter's `qwen/qwen3-embedding-8b` at 1024 dimensions was measured best), and keep `EMBEDDINGS_DOCUMENT_PREFIX="search_document: "` and `EMBEDDINGS_QUERY_PREFIX="search_query: "`. After changing the model, prefix or size on a running server, run `context9-server migrate --force`, change the settings of the server, workers and scheduler alike, restart them, then run `context9-server library:reembed` until it queues nothing; each version answers from full text until it is re-embedded.
- **Alerts and backups.** `ALERT_WEBHOOK_URL` is optional: without it `/admin/status` and `context9-server alerts:check` still show the state. `context9-server backup:run` writes a gpg-encrypted `pg_dump` to your S3-compatible bucket daily when `BACKUP_S3_ENDPOINT` is set (`deploy/restore-drill.sh` proves a dump restores).
- **Limits.** On-demand indexing is the `ONDEMAND_*` settings and per-caller limits the `LIMIT_*` settings of `.env.example`.
- **Security.** context9 only fetches public repositories and sites, refuses private addresses, and treats indexed text as untrusted; see [SECURITY.md](SECURITY.md) to report a problem.

## Keeping the catalogue current

context9 can add popular libraries on its own and check the ones it holds when their packages release. Both are off by default, and run in the `scheduler` service.

In `.env` (`deploy/.env.production` for the production stack):

```shell
GITHUB_TOKEN=                  # needed for discovery and for the hourly scan of GitHub default branches (each repository read about once a day)
CATALOGUE_DISCOVER=true        # weekly, or once the machine wakes: find popular libraries you lack and queue them
CATALOGUE_WEEKLY_TOKENS=       # embedding tokens per seven days, refreshes included; 0 (the default) queues nothing
CATALOGUE_DISK_PATH=/var/lib/context9/ingest   # where free space is measured; empty queues nothing
CATALOGUE_FEEDS=true           # check libraries when their registry reports a release, and scan GitHub hourly
```

`CATALOGUE_DISK_PATH` is read with `df` inside the container, so it has to be on the database's disk. The path above is on Docker's disk, where `deploy/compose.prod.yaml` keeps the database. `compose.yaml` keeps it under `CONTEXT9_DATA_DIR` instead: if that is another disk (as with Docker Desktop), mount a directory of that disk into `scheduler` and name it. The other settings (`CATALOGUE_MAX_INFLIGHT`, `CATALOGUE_MAX_PER_WEEK`, `CATALOGUE_MIN_FREE_BYTES` and more) are in [`.env.example`](.env.example).

Discovery runs inside `scheduler` and at the default depth takes about 140 MB of its memory limit.

With `CATALOGUE_FEEDS` on, a library that a feed or the GitHub scan covers is otherwise checked only every `CATALOGUE_SAFETY_NET_DAYS` (30). It counts as covered only while its watcher is running: a feed pull or a scan that worked in the last 48 hours. A GitHub default branch counts only on the scan, which has to have read the repository, and within 2 hours of a release the feeds saw.

The feeds match releases to libraries by package name. Discovery records the names of what it adds; for libraries you already hold that `seed/popular.json` lists, record them once. The release image has no `seed/` directory, so mount it from your clone:

```shell
docker compose --profile app up -d --wait
docker compose --profile app run --rm -v "$PWD/seed:/app/seed:ro" server catalogue:packages --file seed/popular.json
```

For the production stack, replace `docker compose --profile app` with `docker compose -p context9-selfhost -f deploy/compose.prod.yaml --env-file deploy/.env.production`.

To look first (both work while the switches are off; `catalogue:feeds --dry-run` shows events only once a real pull has stored where to read from) and to see what happened:

```shell
docker compose --profile app exec server context9-server catalogue:discover --dry-run
docker compose --profile app exec server context9-server catalogue:feeds --dry-run
docker compose --profile app exec server context9-server catalogue:report --day 2027-01-04 --vs 2027-01-03
```

`catalogue:report` shows a day's counts, with `--vs` beside another day's and their ratio:

| Counter | Counts |
| --- | --- |
| `remote_check` | checks of a git repository for changes (sites are not counted) |
| `github_api`, `github_graphql` | calls to GitHub |
| `refresh_run` | index runs started by a refresh |
| `feed_pull`, `feed_event`, `feed_failure` | release feeds read, releases of libraries you hold, and reads that failed |

Below the counts is the last discovery: what it added, what it skipped and why. A `Not queueing:` line names the limit that stopped it. Found libraries are queued a few at a time, every ten minutes.

## Funding

There is no hosted context9. Every context9 server serves a `/funding` page (what it costs to run each month and what covers it) and a `/sponsors` page; on a self-hosted one that is, for example, `http://localhost:8000/funding`.

Sponsorship buys acknowledgement only, never ranking, priority, limits or features. To support this project, use [GitHub Sponsors](https://github.com/sponsors/riseno).

## Licence

MIT; see [LICENSE](LICENSE). The documentation context9 serves remains under each project's own licence.

## Contributing

Bug reports, library requests and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md).

## Security

Report a vulnerability privately, never in a public issue: see [SECURITY.md](SECURITY.md).
