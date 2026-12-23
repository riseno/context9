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

Embeddings go through `laravel-rust`'s `ai` feature, to an OpenAI-compatible provider named `embeddings` configured by the `EMBEDDINGS_*` settings in `.env.example`; context9 adds the `nomic-embed-text` task prefixes itself and does not retry a failed request (an indexing step is retried by its workflow, and a client retries a failed query).

Optional enrichment (`ENRICH_ENABLED=true`, off by default until M4's eval shows it helps) asks an OpenAI-compatible chat model (`ENRICH_URL`, `ENRICH_MODEL`, default `llama3.2` on Ollama) for a title and one-sentence description of each snippet whose description is blank or whose title is under 4 characters, at most `ENRICH_MAX_SNIPPETS` (500) per run. The snippet goes to the model as data between tags; an answer is kept only when it is one line, within the length caps, and links nowhere the snippet doesn't. A snippet with the same content as one already enriched copies its label, and three failed answers in a row end the step with a warning while the run goes on with the deterministic text.

## Sources

```shell
cargo run -- library:add pinojs/pino --sync                          # GitHub: owner/name or its URL
cargo run -- library:add https://gitlab.com/owner/name --sync        # GitLab, Bitbucket or any https git host
cargo run -- library:add owner/name --ref v2.0 --sync                # a branch or tag instead of the default branch
cargo run -- library:add --kind llmstxt https://docs.astral.sh/ruff/llms.txt --sync
cargo run -- library:add --kind openapi https://petstore3.swagger.io/api/v3/openapi.json --sync
cargo run -- library:add --kind website https://htmx.org/docs/ --sync
```

A GitHub library's ID is `/owner/name`; on another git host it starts with the host, as `/gitlab.com/owner~name`, so no host can take a GitHub repository's ID. The others are named after their URL: `/llmstxt/docs.astral.sh-ruff`, `/openapi/petstore3.swagger.io-api-v3-openapi.json`, `/websites/htmx.org-docs`. Without `--sync` the run is queued for `laravel queue:work --queue=indexing`. Each run's warnings (skipped pages, config problems, limits reached) are in `index_runs.stats`.

- **Repositories**: Markdown (`.md`, `.markdown`), MDX (imports, exports and JSX tags removed; prose and code kept), Jupyter notebooks (Markdown and code cells), reStructuredText as Sphinx writes it (sections, code blocks, admonitions; build directives dropped) and HTML (only under a `folders` entry, as it is usually build output; the main content without navigation, footers or sidebars). Snippets link to the file on the host at the indexed commit. Stars, the default branch, and a description and license the repository doesn't state come from the GitHub, GitLab or Bitbucket API.
- **No docs**: a repository whose only docs are its root README indexes the README and up to 100 files of at most 64 KB under `examples/` or `example/`; `resolve-library-id` adds "(README and examples only)" to its description.
- **llms.txt**: the file (or an `llms-full.txt`) and the Markdown, text and HTML pages it links on its own host.
- **OpenAPI** 3.0 and 3.1, JSON or YAML: for each operation, a snippet with its parameters, request body and responses, a `curl` call and up to two JSON examples. Only `$ref`s inside the spec are followed, and YAML anchors and aliases are refused.
- **Websites**: crawled from the start URL, see below.

### `context9.json`

An owner controls how a repository is indexed with a `context9.json` at its root; a `context7.json` is read when there is none. A bad file or field is a warning, never a failed run.

| Field | Effect |
| --- | --- |
| `projectTitle`, `description` | the library's title and description |
| `folders` | index only these folders or globs (and HTML only there) |
| `excludeFolders`, `excludeFiles` | leave these out; they win over `folders`. `.git`, `.github`, `node_modules`, `vendor`, `target`, `dist` and `__pycache__` are always left out |
| `disallow: true` | the library's documents are deleted and it is no longer served |
| `redirect: "/owner/name"` | queries are answered from that library, with a note that it moved |
| `rules` | stored (at most 20, each at most 500 characters, control characters removed); not yet shown to agents |
| `previousVersions: [{"tag": "v1.2.0"}]` | on the default branch: each tag the repository has becomes a version, indexed from the tag (within the version cap); a tag dropped from the list is removed again. A tag's own `context9.json` only filters that tag's files |
| `branch` | warned about; the default branch is indexed |

### Limits

| Setting | Default | Limits |
| --- | --- | --- |
| `INGEST_CLONE_TIMEOUT_SECONDS` | `120` | each git command |
| `INGEST_MAX_CLONE_BYTES` | `200000000` | what a clone may transfer and write |
| `INGEST_MAX_FILES` | `2000` | documentation files in a repository |
| `INGEST_MAX_FILE_BYTES` | `1000000` | one file or page (bigger files are skipped) |
| `INGEST_MAX_TOTAL_BYTES` | `50000000` | all of a library's files or pages |
| `INGEST_MAX_SPEC_BYTES` | `5000000` | an OpenAPI spec |
| `INGEST_HTTP_TIMEOUT_SECONDS` | `15` | each HTTP request, per redirect hop |
| `INGEST_MAX_REDIRECTS` | `5` | redirects per request |
| `INGEST_CRAWL_MAX_PAGES` | `200` | requests per llms.txt or website run, sitemaps included |
| `INGEST_CRAWL_MAX_DEPTH` | `3` | links followed from a website's start page |
| `INGEST_CRAWL_MAX_SECONDS` | `300` | a crawl, checked before each request and between a page's links |
| `INGEST_CRAWL_DELAY_MS` | `500` | the pause between two requests to a site |

Every HTTP fetch is https only, to public addresses only (checked again on every redirect), with its body cut off at the cap; git is https only too and follows no redirects. Both connect to the address that was checked, git through `http.curloptResolve`. Snippets are cut to about 4000 tokens. `INGEST_ALLOW_LOCAL=true` permits `file://` repositories and private hosts for tests and demos.

### Crawling

A website is crawled breadth first from its start URL, as `context9bot`. Its `robots.txt` is honored (the group for `context9bot`, else `*`; the longest matching rule wins, `Allow` on a tie; `*` and `$` patterns, at most 200 `*` across the rules kept). A `robots.txt` that is missing (any 4xx) allows everything; a 5xx or no answer stops the crawl. A `Crawl-delay` is honored up to 10 seconds. The start URL is crawled along with the pages of the sitemaps its `robots.txt` lists on the same host (else `/sitemap.xml`, one level of sitemap index); each sitemap is read once, as a request within the crawl's budget and delay, until the page cap is queued. Only pages in the start URL's directory are visited: same scheme, host and port, no query string, no images, archives, scripts or styles. A page that redirects off the site, out of the start URL's directory or to a page `robots.txt` disallows is skipped. HTML and Markdown pages are kept.

### Adding repositories over HTTP

With `INGEST_ADMIN_TOKEN` set, `POST /api/v2/add/repo/{github,gitlab,bitbucket,git}` adds a repository and queues it for the operator holding the token; see [CONTRACT.md](CONTRACT.md#adding-a-repository-ours).

### Known limits

- Git doesn't follow redirects (`http.followRedirects=false`), so a renamed GitHub repository must be added by its current URL.
- The clone byte cap is polled every 200 ms and checked again after the clone, so a very fast transfer can overshoot the cap before git is stopped, but the clone then still fails.
- Crawls are sequential, stay on one origin and skip URLs with query strings; sites rendered by JavaScript are not supported.
- `context9.json`'s `branch` is warned about and not applied, and `rules` are stored but not shown to agents yet.
- Nested GitLab subgroups, AsciiDoc and docs extracted from code comments are not supported.
- The language boost's size and one `UPDATE` per embedded snippet (review #17) are left for M4.
