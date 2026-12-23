# context9

Free, open-source alternative to Context7: up-to-date library docs for AI coding agents.

context9 indexes the Markdown docs of public repositories, embeds them with a local model, and serves them over MCP (`resolve-library-id`, `query-docs`) and a Context7-compatible `/api/v2` HTTP API, so existing Context7 clients work against it unchanged. It is built on Laravel for Rust 0.5 with Postgres and pgvector, and ships a small `context9` binary that serves the MCP tools on stdio.

Status: milestone 1 (one library indexed locally with Docker Compose, both tools over HTTP and stdio). Start with [docs/QUICKSTART.md](docs/QUICKSTART.md); the design is in [docs/PLAN.md](docs/PLAN.md), the compatibility contract in [docs/CONTRACT.md](docs/CONTRACT.md), and the acceptance check in [docs/smoke.md](docs/smoke.md).

MIT licensed; see [LICENSE.md](LICENSE.md).
