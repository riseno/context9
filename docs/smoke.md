# M1 smoke list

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
