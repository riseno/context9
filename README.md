# context9

Free, open-source alternative to Context7: up-to-date library docs for AI coding agents.

context9 indexes the docs of public git repositories (GitHub, GitLab, Bitbucket or any https host: Markdown, MDX, Jupyter notebooks, reStructuredText and HTML), `llms.txt` files, OpenAPI specs and documentation websites, embeds them with a local model, and serves them over MCP (`resolve-library-id`, `query-docs`) and a Context7-compatible `/api/v2` HTTP API, so existing Context7 clients work against it unchanged. It is built on Laravel for Rust 0.5 with Postgres and pgvector, and ships a small `context9` binary that serves the MCP tools on stdio.

Status: milestone 3. On top of milestone 2's sources and formats, the owner's `context9.json`, the README-and-examples fallback and the caps on every fetch: tags and branches as versions (added by the operator or the owner's `previousVersions`, at most 10 per library), `version` answered exactly, by semver range or by falling back to `latest` with a note naming the version served, vectors reused across versions and re-indexes, a scheduled refresh that re-indexes a version only when `git ls-remote` shows a new commit (more often for popular libraries), an operator refresh route and a signed GitHub webhook, and optional LLM titles for weak snippets, off by default. Start with [docs/QUICKSTART.md](docs/QUICKSTART.md); the design is in [docs/PLAN.md](docs/PLAN.md), the compatibility contract in [docs/CONTRACT.md](docs/CONTRACT.md), and the acceptance check in [docs/smoke.md](docs/smoke.md).

MIT licensed; see [LICENSE.md](LICENSE.md).
