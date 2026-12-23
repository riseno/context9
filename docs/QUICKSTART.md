# Quickstart

From a clone to MCP answers about one indexed library, [pino](https://github.com/pinojs/pino), on your machine. You need Docker, a Rust toolchain (1.99 or newer) and, for the last steps, [Claude Code](https://claude.com/claude-code) or another MCP client.

```shell
git clone <this repository> context9 && cd context9
scripts/demo.sh
cargo run
```

`scripts/demo.sh` creates `.env` from `.env.example` and an app key, starts Postgres and Ollama with Docker Compose (their data goes to `CONTEXT9_DATA_DIR`, `./storage/docker` by default), downloads the `nomic-embed-text` model (274 MB), runs the migrations, indexes `pinojs/pino` and prints the indexed version's counts. The first `cargo run` compiles the server, and embedding runs on the CPU, so the script takes several minutes. `cargo run` then serves the API and MCP at `http://127.0.0.1:8000` (set `SERVER_PORT` in `.env` to use another port). Leave it running and use a second terminal:

```shell
cargo build --release -p context9-cli
target/release/context9 docs /pinojs/pino "How do I redact sensitive fields?"
claude mcp add --transport http context9 http://127.0.0.1:8000/mcp
claude mcp add context9-stdio -- "$PWD/target/release/context9" mcp
```

The `docs` command prints the snippets that `query-docs` returns; `target/release/context9 search pino` prints what `resolve-library-id` returns. Add the server to Claude Code over HTTP (`/mcp`), or over stdio through the `context9` binary, which forwards to the API at `CONTEXT9_API_URL` (default `http://127.0.0.1:8000/api`). Then ask Claude Code something like "use context9 to show me how to create a child logger in pino".

Index another repository with `cargo run -- library:add <owner>/<repo> --sync`; `library:reindex` and `library:remove` take the library ID, such as `/pinojs/pino`. The upstream Context7 MCP server also works against context9: start it with `CONTEXT7_API_URL=http://127.0.0.1:8000/api` (see [CONTRACT.md](CONTRACT.md#conformance-check)).
