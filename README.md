# context9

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

or in the `.mcp.json` of Claude Code or VS Code (other clients spell it differently, Gemini CLI takes `url` to mean SSE: see [docs/CLIENTS.md](docs/CLIENTS.md)):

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

The exact configuration for Claude Code, Cursor, VS Code, Codex, Gemini CLI and others is in [docs/CLIENTS.md](docs/CLIENTS.md). Then ask your agent something like "use context9 to show me how to redact fields in pino".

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

Parameters, errors and limits are in [docs/CONTRACT.md](docs/CONTRACT.md). Existing Context7 clients work against context9 by setting their API base URL, for example `CONTEXT7_API_URL=https://context9.example.com/api`.

## Add a library

- **On demand.** Where the server has it turned on, asking for a library nobody has added (by name in `resolve-library-id`, or by `/owner/name` in `query-docs`) queues it for indexing, and the answer says to ask again. It needs a public repository under an OSI-approved licence with at least 100 stars.
- **Submit.** Log in with GitHub and use [/submit](https://context9.example.com/submit), or `POST /api/v2/submissions` with your API key. Your GitHub account must be 30 days old. A repository no package registry names waits for an operator's review.
- **On your own server**, `context9-server library:add owner/name --sync` adds any source: see [docs/QUICKSTART.md](docs/QUICKSTART.md#sources).

Project owners control what is indexed with [`context9.json`](docs/QUICKSTART.md#context9json), and can have a library removed: [docs/TAKEDOWN.md](docs/TAKEDOWN.md).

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

This is the local setup: it listens on `127.0.0.1` only and uses a development database password. To serve others over HTTPS, use `deploy/compose.prod.yaml` (see [docs/QUICKSTART.md](docs/QUICKSTART.md#hosting)).

## Configuration

Settings are environment variables, each described in [`.env.example`](.env.example). Common ones:

- embeddings, local or hosted: [docs/QUICKSTART.md](docs/QUICKSTART.md#embeddings)
- hosting, backups and alerts: [docs/QUICKSTART.md](docs/QUICKSTART.md#hosting), [docs/ops/RUNBOOK.md](docs/ops/RUNBOOK.md)
- on-demand limits: [docs/QUICKSTART.md](docs/QUICKSTART.md#on-demand-libraries)
- security: [docs/SECURITY-MODEL.md](docs/SECURITY-MODEL.md)

## Funding

Each server has a page with what it costs to run each month and what covers it: [`/funding`](https://context9.example.com/funding).

Sponsorship buys acknowledgement only, never ranking, priority, limits or features: [`/sponsors`](https://context9.example.com/sponsors).

## Licence

MIT; see [LICENSE](LICENSE). The documentation context9 serves remains under each project's own licence.

## Contributing

Bug reports, library requests and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md).

## Security

Report a vulnerability privately, never in a public issue: see [SECURITY.md](SECURITY.md).
