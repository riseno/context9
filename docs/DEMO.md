# Demo

`scripts/demo.sh` shows milestone 3 end to end on one real library, [itsdangerous](https://github.com/pallets/itsdangerous), indexed at its default branch (`latest`) and at its tag `2.1.2`, then a second, [markupsafe](https://github.com/pallets/markupsafe), indexed on demand because an agent asked for it:

1. Docker Compose starts Postgres (pgvector) and Ollama; the `nomic-embed-text` model is pulled once.
2. The server is built, the migrations run, and both versions are indexed (61 snippets at `main`, 85 at `2.1.2`).
3. `scripts/stack.sh up` starts the server on port 8091 (`DEMO_PORT`), the queue worker and the scheduler, and they stay running, so a queued library indexes without `--sync`.
4. `resolve-library-id` over MCP (`/mcp`) finds the library; the search API behind it lists its other version, `["2.1.2"]` (the tool's text, like upstream's, has no versions line).
5. `query-docs` asks the same question three times: with the exact version `2.1.2`, with the range `^2.1`, and with no version. Each answer is followed by the version that answered it, read from the commit its `Source:` links are pinned to, and by the `version` object of the same request's JSON form. The range answer starts with `Note: version ^2.1 resolved to 2.1.2.`; with no version, `latest` answers.
6. `library:refresh` checks both versions with `git ls-remote`, finds their refs unchanged, and starts nothing: `Checked 2 versions: 0 started, 0 failed.`, with the same generations, index runs and `indexed` times before and after; only `checked` moves.
7. The upstream Context7 MCP server, `@upstash/context7-mcp@4.9.19` from npm, unmodified, runs over stdio with `CONTEXT7_API_URL` pointed at context9 and answers `initialize`, `tools/list`, `resolve-library-id` and `query-docs`.
8. A library nobody added: the same client asks `resolve-library-id` for `markupsafe`, which the database has never seen (a library left by an earlier run is removed first). The stack runs with `ONDEMAND_ENABLED=true`, so the answer is not an error and lists `/pallets/markupsafe`, the repository PyPI names, as being indexed; `query-docs` for that ID says the same. The demo asks again every 15 seconds, printing only changed answers, until the worker has indexed it (it gives up after 5 minutes), then prints the first snippet and the library's row, `origin` `on_demand`.

## Run it

You need Docker with Compose v2, a Rust toolchain (1.99 or newer), git 2.37 or newer, `jq`, and Node.js with `npx`. Ports 5432 (Postgres), 11434 (Ollama) and 8091 must be free (Postgres and Ollama are published on 127.0.0.1 only; a stack started before that change keeps its old binding until its next `docker compose up`); set `DEMO_PORT` to serve elsewhere.

```shell
git clone <this repository> context9 && cd context9
scripts/demo.sh | tee demo-transcript.md
```

The script prints Markdown, so the tee'd file reads as a transcript. The first run builds the server (several minutes) and downloads the model (274 MB); indexing both versions then takes one to two minutes on a laptop CPU, the tag the shorter part, as it reuses the vectors of the text it shares with `main`. A second run skips what is already there and reuses a server already answering on the port. Compose keeps its data under `CONTEXT9_DATA_DIR` (`./storage/docker` unless you set it).

## Connect Claude Code

With the server running on port 8091, add it over HTTP, or over stdio through the upstream Context7 client:

```shell
claude mcp add --transport http context9 http://127.0.0.1:8091/mcp
claude mcp add context9-upstream -e CONTEXT7_API_URL=http://127.0.0.1:8091/api -- npx -y @upstash/context7-mcp@4.9.19
```

or put the same two servers in a project's `.mcp.json`:

```json
{
  "mcpServers": {
    "context9": {
      "type": "http",
      "url": "http://127.0.0.1:8091/mcp"
    },
    "context9-upstream": {
      "type": "stdio",
      "command": "npx",
      "args": ["-y", "@upstash/context7-mcp@4.9.19"],
      "env": { "CONTEXT7_API_URL": "http://127.0.0.1:8091/api" }
    }
  }
}
```

Then ask, for example, "use context9 to show me how itsdangerous signs a value that expires, for version 2.1.2". context9's own stdio binary works too: `cargo build --release -p context9-cli`, then `claude mcp add context9-stdio -e CONTEXT9_API_URL=http://127.0.0.1:8091/api -- "$PWD/target/release/context9" mcp`.

## Stop it

```shell
scripts/stack.sh down
docker compose down
```
