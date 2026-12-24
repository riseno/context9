# Smoke lists

## M1

Ten questions about the demo library, `/pinojs/pino` at commit `1cb7c3a` (457 snippets). A question passes when a snippet from the expected document is among the first three `Source:` lines that `context9 docs /pinojs/pino "<question>"` prints.

| # | Question | Expected document | Top three sources, 2026-12-23 | Result |
| --- | --- | --- | --- | --- |
| 1 | How do I redact sensitive fields from log output? | `docs/redaction.md` | redaction, redaction, redaction | pass |
| 2 | How do I create a child logger with extra bindings? | `docs/child-loggers.md` | child-loggers, api `#loggerchildbindings-options--logger`, child-loggers | pass |
| 3 | How do I pretty print logs during development? | `docs/pretty.md` | pretty, pretty, README `#development-formatting` | pass |
| 4 | How do I send logs to a transport in a worker thread? | `docs/transports.md` | api `#pinotransportoptions--threadstream`, README `#transports--log-processing`, transports `#v7-transports` | pass |
| 5 | How do I use pino in the browser? | `docs/browser.md` | browser, api `#pinodestinationopts--sonicboom`, browser | pass |
| 6 | How do I log requests in Express? | `docs/web.md` | ecosystem `#frameworks`, web `#pino-with-express`, web `#pino-with-restify` | pass |
| 7 | How do I bundle pino with esbuild or webpack? | `docs/bundling.md` | README `#bundling-support`, bundling `#webpack-plugin`, bundling `#esbuild-plugin` | pass |
| 8 | How do I make logging asynchronous and flush on exit? | `docs/asynchronous.md` | api `#loggerflushcb`, asynchronous, asynchronous | pass |
| 9 | How do I change the log level at runtime? | `docs/api.md` | ecosystem `#utilities`, api `#event-level-change`, api `#event-level-change` | pass |
| 10 | How do I rotate log files? | `docs/help.md` | help `#log-rotation`, help `#log-rotation`, help | pass |

Result: 10 of 10 pass.

Latency of `GET /api/v2/context` for the ten questions, twice each (20 calls, `curl -w '%{time_total}'`), on an Apple M5 Pro with Ollama on the CPU in Docker Desktop and the debug server build from `cargo run`:

| Run | p50 | p95 | max |
| --- | --- | --- | --- |
| First, right after indexing | 990 ms | 1528 ms | 1792 ms |
| Second | 466 ms | 628 ms | 655 ms |

Embedding the question is most of each call: the same Ollama took 0.26–0.59 s for one question on its own. Retrieval over 457 snippets takes a few milliseconds (see [the latency spike](spikes/retrieval-latency.md) for 100k).

To repeat the check (`want`, not `path`, because zsh ties `path` to `PATH`):

```shell
while IFS='|' read -r question want; do
  top=$(target/release/context9 docs /pinojs/pino "$question" | grep '^Source: ' | head -3)
  printf '%s\n' "$top" | grep -q "/$want" && echo "pass  $question" || echo "FAIL  $question"
done <<'LIST'
How do I redact sensitive fields from log output?|docs/redaction.md
How do I create a child logger with extra bindings?|docs/child-loggers.md
How do I pretty print logs during development?|docs/pretty.md
How do I send logs to a transport in a worker thread?|docs/transports.md
How do I use pino in the browser?|docs/browser.md
How do I log requests in Express?|docs/web.md
How do I bundle pino with esbuild or webpack?|docs/bundling.md
How do I make logging asynchronous and flush on exit?|docs/asynchronous.md
How do I change the log level at runtime?|docs/api.md
How do I rotate log files?|docs/help.md
LIST
```

## M2

One library per new source kind, indexed for real on 2026-12-23 with the compose embedder (`nomic-embed-text` in Ollama on the CPU) and the debug server, then asked over MCP (`POST /mcp`, `tools/call` `query-docs`). Kinds without a natural public example (a notebook repository, a docs-less repository, a redirected and a disallowed library) are small local `file://` repositories added with `INGEST_ALLOW_LOCAL=true`. A question passes when its expected section is among the first three snippets.

```shell
cargo run -- library:add pmndrs/valtio --sync                                              # 301 snippets, 181 s
cargo run -- library:add pallets/itsdangerous --sync                                       # 61 snippets, 34 s
cargo run -- library:add --kind llmstxt https://docs.astral.sh/ruff/llms.txt --sync        # 16 pages, 532 snippets, 330 s
cargo run -- library:add --kind openapi https://petstore3.swagger.io/api/v3/openapi.json --sync   # 38 snippets, 21 s
cargo run -- library:add --kind website https://htmx.org/docs/ --sync                      # 1 page, 158 snippets, 92 s
INGEST_ALLOW_LOCAL=true cargo run -- library:add local/notebook --url file:///path/to/notebook.git --sync   # likewise docsless, redirect, disallow
```

| Kind | Library | Question | Expected | Top three, 2026-12-23 | Result |
| --- | --- | --- | --- | --- | --- |
| MDX, GitHub | `/pmndrs/valtio` | How do I subscribe to changes in a proxy state? | `docs/api/advanced/subscribe.mdx` | subscribe.mdx `#subscribe-from-anywhere`, README `#subscribe-from-anywhere`, subscribe.mdx | pass |
| MDX, GitHub | `/pmndrs/valtio` | How do I use a proxy state in a React component with useSnapshot? | README `#react-via-usesnapshot` | migrating-to-v2.mdx `#resolving-promises`, README `#react-via-usesnapshot`, getting-started.mdx | pass |
| RST (Sphinx) | `/pallets/itsdangerous` | How do I sign a value that expires after a while? | `docs/timed.rst` | timed.rst `#signing-with-timestamps` (three) | pass |
| RST (Sphinx) | `/pallets/itsdangerous` | How do I make a URL-safe token from JSON data? | `docs/url_safe.rst` | README `#a-simple-example`, url_safe.rst `#url-safe-serialization`, concepts.rst `#the-salt` | pass |
| llms.txt | `/llmstxt/docs.astral.sh-ruff` | How do I ignore a rule for a single file? | linter or configuration page | linter/index.md ("File-level"), configuration/index.md (two) | pass |
| llms.txt | `/llmstxt/docs.astral.sh-ruff` | How do I format code with ruff instead of Black? | formatter page | llms.txt, formatter/index.md, faq/index.md | pass |
| OpenAPI | `/openapi/petstore3.swagger.io-api-v3-openapi.json` | How do I find pets by status? | `GET /pet/findByStatus` | GET /pet/findByStatus (info and curl), GET /pet/findByTags | pass |
| OpenAPI | `/openapi/petstore3.swagger.io-api-v3-openapi.json` | How do I place an order for a pet? | `POST /store/order` | POST /store/order first | pass |
| Website | `/websites/htmx.org-docs` | How do I trigger a request on a custom event? | "Triggering Requests" | Special Events, Triggering Requests, Configure a Request With Events | pass |
| Website | `/websites/htmx.org-docs` | How do I swap content out of band? | "Out of Band Swaps" | Out of Band Swaps (two), Swapping | pass |
| Notebook | `/local/notebook` | How do I load a dataset and cache it? | `docs/intro.ipynb` | intro.ipynb `#loading-datasets` (prose and the Python cell) | pass |
| Docs-less | `/local/docsless` | How do I ping a host five times? | README and `examples/basic.py` | README `#quickping`, `Example: examples/basic.py`; `resolve-library-id` ends the description with "(README and examples only)" | pass |
| Redirected | `/local/redirect` (`"redirect": "/pmndrs/valtio"`) | How do I subscribe to changes in a proxy state? | valtio's answer with a note | "Note: /local/redirect has moved to /pmndrs/valtio.", then valtio's subscribe.mdx | pass |
| Disallowed | `/local/disallow` (`"disallow": true`) | What do the docs say? | a tool error | `isError: true`, the 404 text | pass |

Result: 14 of 14 pass. The two GitHub repositories also got their stars, license and default branch from the GitHub API (valtio: MIT, `main`; itsdangerous: BSD-3-Clause). The htmx crawl kept one page, by design: the start page's other `/docs/` links are anchors into the same page, and the rest of the site is outside `/docs/`.

The automated tests cover the same kinds against faked HTTP and local repositories: `tests/ingest_llms.rs`, `tests/ingest_openapi.rs`, `tests/ingest_website.rs`, `tests/host.rs`, and the MDX, notebook, fallback, redirect and disallow cases in `tests/index_library_version.rs`.

To repeat a query over MCP (with the server on `SERVER_PORT`, 8000 by default):

```shell
curl -s http://127.0.0.1:8000/mcp -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"query-docs","arguments":{"libraryId":"/openapi/petstore3.swagger.io-api-v3-openapi.json","query":"How do I find pets by status?"}}}'
```

## M3

Run on 2026-12-23 with the compose embedder (`nomic-embed-text` in Ollama on the CPU) and the debug build. The two-version library is a local repository, `/local/m3demo`, added with `INGEST_ALLOW_LOCAL=true`: `docs/routing.md` describes routing "in version 15.4" at the tag `v15.4.3` and "in version 16" on `main`.

```shell
cargo run -- library:add local/m3demo --url file:///path/to/m3demo.git --sync    # latest: 4 snippets, 16 s
cargo run -- library:version:add /local/m3demo v15.4.3 --sync                   # 4 snippets, 15 s; embedding reused 1, embedded 3
```

| `version` asked for | Served | Note in the answer |
| --- | --- | --- |
| none | `latest` ("in version 16") | none |
| `v15.4.3`, `15.4.3` | `v15.4.3` ("in version 15.4") | none |
| `^15.4.3` | `v15.4.3` | `Note: version ^15.4.3 resolved to v15.4.3.` |
| `^15` | `v15.4.3` | `Note: version ^15 resolved to v15.4.3.` (JSON: `"status": "resolved"`) |
| `v14`, `release/1.x` | `latest` | `Note: version v14 is not indexed; showing latest.` |

`resolve-library-id` lists `versions: ["v15.4.3"]`, and `query_stats` counted the day's 13 answers for `/local/m3demo`.

Refresh, with `QUEUE_CONNECTION=sync` so started runs finish in the command:

| Step | Output | The run |
| --- | --- | --- |
| `library:refresh /local/m3demo`, nothing moved | `Checked 2 versions: 0 started, 0 failed.` | none |
| a commit pushed to `main` (a new "Errors" section), `library:refresh /local/m3demo` | `Checked 2 versions: 1 started, 0 failed.` | `latest` generation 2 at the new commit; embedding reused 4, embedded 1 |
| `library:reindex /local/m3demo --sync` (forced) | `Indexed 5 snippets` | generation 3; embedding reused 5, embedded 0 |
| `library:refresh /local/m3demo --force` | `Checked 2 versions: 2 started, 0 failed.` | both versions re-indexed with embedded 0 |

Address pinning against a real host: `library:add pallets/itsdangerous --sync` (61 snippets, 86 s) and `library:refresh /pallets/itsdangerous` (`Checked 1 versions: 0 started, 0 failed.`), with a `git` wrapper first on `PATH` that sets `GIT_TRACE_CURL` (context9 runs git with a cleared environment, so the variable has to be set by the wrapper). The check ran `git … -c http.curloptResolve=github.com:443:20.26.58.32 ls-remote --symref -- https://github.com/pallets/itsdangerous HEAD`, and curl logged `Added github.com:443:20.26.58.32 to DNS cache`, `Hostname github.com was found in DNS cache` and `Connected to github.com (20.26.58.32) port 443`: git connected to the address context9 had checked. The first attempt at this add failed: the HTTP client's 30 seconds per request ended a CPU embedding batch early, which the fix in `ai::lift_request_timeout` addresses.

Enrichment (removed in M4, `docs/eval/DECISIONS.md`), with `ENRICH_ENABLED=true ENRICH_MODEL=qwen2.5:0.5b` on the same Ollama, then `library:reindex /local/m3demo --sync`: the README snippet got the title "Context9 web framework" and a one-sentence description (`enriched = true`); the next three answers timed out at `ENRICH_TIMEOUT_SECONDS` (60), so the step stopped with "enrichment stopped after three failed answers in a row" and the run finalized with the other snippets' own text. On this CPU-only Docker Ollama the chat and embedding models take turns in memory; one answer asked directly took 110 s.

The upstream `@upstash/context7-mcp` check with `version: "^15.4.3"` is recorded in [CONTRACT.md](CONTRACT.md#conformance-check).
