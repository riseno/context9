# The fastapi "Server Error"

Production MCP, 2026-12-27: `query-docs /fastapi/fastapi` with `language=Python` answered
`context9 could not answer: Server Error`; a retry without `language` worked.

## Cause (inferred)

Production's logs were not read. What follows is what the code and the local reproduction make likely, the order of the two calls included.

The web server's 8 s statement timeout (`DB_WEB_STATEMENT_TIMEOUT_MS`) most likely cancelled the ranking query
of `query_served`. Its **vector half** is the expensive one: an exact scan of the version, which read
each of 20,000 vectors (1024 dimensions, 4 KB, stored in TOAST) from TOAST **twice**, once for the
`vector_dims` filter and once for the distance. On MCP any internal error reads `Server Error`; on
REST the same cancel is `503 timeout`.

`language` was probably a coincidence: it changes the cache key and a rank multiplier, not the SQL.
Inferred: the first, cold call was cancelled and left the pages in memory, so the retry finished.

## Reproduction

A scratch Postgres (`pgvector/pgvector:pg17`, `--cpus 0.25 --memory 1g`, `shared_buffers=128MB`):
the eval dump, fastapi indexed with translations and history uncapped (20,444 snippets at `0ec2409`,
production had 20,621), and padding copies of them up to 341,758 snippets and 2.4 GB (production:
340k, 2.5 GB). Vectors are random 1024-dimension ones from a local stand-in for OpenRouter. The
server was a dev build on the host.

`EXPLAIN (ANALYZE, BUFFERS)` of the halves of the query, `/fastapi/fastapi`, database restarted and
the VM's page cache dropped ("cold"):

| half | time, cold | time, warm | buffers | of which read, cold |
| --- | --- | --- | --- | --- |
| vector: index scan of 20,444 rows, top 100 | 1,473 ms (1,018 ms I/O) | 900-1,100 ms | 181,871 | 18,461 (144 MB) |
| full text, any word (the fallback): 3,884 matches ranked | 192 ms | | 8,135 | 3,139 |
| full text, all words: 482 matches ranked | 18 ms | 2 ms | 1,674 | 890 |

So it is not `ts_rank_cd` over tens of thousands of matches: the full-text half is under 200 ms,
and no bound was added to it. A real cold read on Neon fetches those 18,461 pages from its storage
service, far slower than the local disk here.

End to end, before the fix:

- a first cold call took 6.8 s, the next question's 5.1 s, against the 8 s limit (later cold calls
  0.6-1.4 s: the host still had the files cached, which dropping the VM's cache does not undo);
- warm, one at a time: 0.8-0.9 s;
- 40 concurrent uncached queries, cold: MCP `context9 could not answer: Server Error` for 3 of 40,
  REST `503 {"error":"timeout"}` for 2 of 40, the log `canceling statement due to statement timeout`
  on the `WITH vec AS` query. Both `language=Python`.

## Ruled out

- **Full-text half**: see the table.
- **Query embedding timeout** (`EMBEDDINGS_QUERY_TIMEOUT_SECONDS`, the framework's 30 s): a failed
  embedding is caught and answered from full text. It errors only when full text also finds
  nothing, which "Depends" in fastapi does not.
- **Panic, or rendering translated text**: the message is the one `mcp_tools::failed` writes for a
  returned error, and hundreds of answers holding ja, ko, hi and other pages rendered.
- **Pool exhaustion** (30 s acquire timeout): would read the same on MCP, but did not occur with 40
  concurrent requests.

## Fix

1. A cancelled ranking query is run once more in the same request, by full text alone over a
   quarter of the candidates, under `SET LOCAL statement_timeout = '3s'`. The answer is a `200`
   noting `the library is busy; ranked by full text alone`, with no `ETag`, never cached. If that
   is cancelled too, or finds nothing, REST answers `503 timeout` and MCP the tool error
   `The library is busy; try again`.
2. The vector half tells a vector of another length by `pg_column_size` (which reads only the
   TOAST pointer), so each vector is read once: 181,871 buffers to about 93,000, median of 12 warm
   runs 1,083 ms to 746 ms.

After, on the same container: cold singles 1.4, 0.5 and 0.5 s and warm 0.2-0.65 s for `Depends`
questions under `language=Python`; four bursts of 40 concurrent cold queries, no error and no
cancel (slowest 8.0 s, a few `429` from the rate limit). In a burst, before the fix and after, the
embedder's shed answers most queries from full text, so only some run the vector scan at once, and
the burst's error count is noisy; the 30 % on the vector half is the measure. The eval's returned lists are unchanged.
With the limit cut to 500 ms a cancelled ranking answered from full text in 0.72 s in all.

## What is left

- The exact scan still grows with the version: a cold read of a 45,000-snippet one (ruff) can pass
  8 s on 0.25 CU, and then answers from full text. `docs/COSTS.md` sets the HNSW index at 100,000
  snippets in a version; if the busy note shows up in production, that trigger is too high for
  0.25 CU.
- The M7 ingest rules and `library:prune-translations` take fastapi to about 2,000 snippets
  ([PRUNE-MEASURED.md](PRUNE-MEASURED.md)), which removes the cause for this library.
