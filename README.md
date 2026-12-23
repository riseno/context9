# context9

Free, open-source alternative to Context7: up-to-date library docs for AI coding agents.

context9 indexes the Markdown docs of public repositories, embeds them with a local model, and serves them over MCP (`resolve-library-id`, `query-docs`) and a Context7-compatible `/api/v2` HTTP API. It is built on Laravel for Rust 0.4 with Postgres + pgvector. Status: milestone 1 in progress; see [docs/PLAN.md](docs/PLAN.md).
