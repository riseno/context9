# Load test

## Response cache

`GET /api/v2/context`, MCP `query-docs` (which shares the text answers) and `GET /api/v2/libs/search` keep their answers in the framework cache's default store, `CACHE_STORE` (`docs/CONTRACT.md`, "Caching"; `src/retrieval/cache.rs`).

**The store: `database`.** Laravel Cloud sets `CACHE_STORE=database` (our migrations create the cache tables), and the self-hosted compose uses it too. It is one table shared by every replica, so an answer one instance computed serves them all, and a takedown on one holds for all. The `memory` store was not chosen: it is per process, so each replica would embed the same query again, and it is unbounded (it drops only expired entries, after a batch of writes). Valkey would need the `redis` feature and is not attached (ruling C2). The choice does not wait on Task 23's numbers: on Cloud without Valkey the database is the only shared store.

**Cost per request**, in statements on the store's connection, besides the throttle's own (which uses the same store) and the library's resolution, which runs before the cache is read on every context call (2 to 3 reads), or the search's resolve epoch (1 read, `max(updated_at)` over libraries):

| Answer | Response-cache statements |
| --- | --- |
| hit | 1 read: `SELECT value, expiration FROM cache WHERE key = …` (the primary key); a context hit also counts the library's query (1 upsert into `query_stats`), as a miss does |
| miss | 1 read, then 1 write after the answer is made: an upsert of its row |
| a hit on an expired row | 1 read and 1 delete, then the miss's write |

A miss also costs what an uncached answer costs: the query embedding and the ranking query for a context call, the resolver's reads (and any on-demand lookup) for a search.

**Bounds.**

- Entries: an answer is kept in one of `CACHE_RESPONSE_MAX_ENTRIES` (5000) slots, chosen by the hash of its key, so the table never holds more than 5000 answers, whatever the traffic; a new answer replaces the one in its slot. The cost is hit rate, not memory: 5000 distinct answers fill about 63% of the slots, and two hot answers that share a slot replace each other (the `ponytail:` note in `src/retrieval/cache.rs`).
- Time: a context answer is kept `CACHE_RESPONSE_SECONDS` (3600), a search answer 60 seconds. The database store prunes expired rows about once an hour on its own, in batches of 1000, and `cache:prune` prunes them at once.
- Size: an answer is at most its 5000-token budget, about 20 to 30 KB of text or JSON, so a full cache is up to about 150 MB before Postgres compresses the values (TOAST). Measured on the rehearsal stack in Task 23 (`pg_total_relation_size('cache')`): TODO(task 23).

**Counters.** `metrics::CACHE_HIT` and `CACHE_MISS` count lookups in each process; Task 19 exports them.

**Not covered.** Concurrent first requests for one key each miss and each embed (there is no single flight), so "500 identical queries, 1 embedding" holds when the first request lands alone; N at once can cost up to N embeddings.

## Load shedding

Under load context9 sheds quality before access, in a fixed order (`src/retrieval/shed.rs`, the `inflight_gate` middleware in `src/http/middleware/mod.rs`; settings in `src/config/limits.rs`):

1. **A cache hit is served in every shed mode.** It needs no embedding and no permit, and carries no degraded header.
2. **Then answers turn lexical.** A query whose vector is not in the in-process query-vector cache needs one of `SHED_EMBED_PERMITS` (2) for the provider call alone, never around the database; taking one never waits, and dropping it gives it back, also on a timeout. A query that finds no permit free is answered from full text alone, the path a version embedded in another space already takes; that sheds only the queries that overlap a busy embedder, and the next one to find a permit free embeds again. Once the p95 of the last 20 query embeddings is above `SHED_EMBED_P95_MS` (8000), every query is answered so for 30 seconds after it was last seen, so a slow embedder's mode does not flap. The p95 is of the wall time `ai::embed` records for `QUERY_EMBEDS`, one measurement for both. `/ready`'s embedder probe is a query embedding too, at most one per 15 seconds per process: it holds one of the permits for up to 2 seconds, and its wall time counts in `QUERY_EMBEDS` and the p95 ring like a query's, a failed probe as a failed query embedding. Slow embeddings count once: the ring of 20 starts over when they trip it, so with nothing embedded while lexical the embedder is tried again after the 30 seconds, and the first slow call trips it again. Below 20 embeddings, at startup as after a trip, the p95 is the slowest of them. A lexical answer, or one ranked without its vector because the embedding failed, carries `X-Context9-Degraded: lexical` and has no `ETag` or `Cache-Control`; a `404` of a shed query that nothing matches by full text carries the header too. A shed answer is kept 60 seconds (never longer than `CACHE_RESPONSE_SECONDS`, so none while that is 0) under a `degraded:` key that only a lexical query reads, in slots of its own; one whose embedding failed is not kept, as a failure is no reason for the next query to be lexical. A shed never pushes out the answers served through it, so the table holds at most 2 × `CACHE_RESPONSE_MAX_ENTRIES` rows.
3. **Then anonymous callers get 503.** Past `SHED_MAX_INFLIGHT` (64) requests in flight in the process, an anonymous request is answered `503` with `Retry-After: 5` (`{"error": "busy"}` on `/api`, a JSON-RPC error `-32005` on `/mcp`, text on a page); one with a key is let in up to twice that, 128. The gate runs first in the web and API groups and on `/mcp`, before the session, the key guard and the throttle, so a request turned away costs no database work and spends no quota. `/up`, `/ready` and `/metrics` are outside those groups, so health checks and scrapes always get through (`observability::metrics_answer_while_the_gate_is_full`). A key is told by its `ctx9sk-` prefix at the gate, and the guard after it refuses an unknown one with a 401: a forged key buys no answer, but it does buy the keyed headroom, up to 128 in flight, each doing the guard's key lookup and its network's throttle count before the 401 (or the 429 once the network's minute is spent). That is accepted rather than gating on verified keys: an in-memory set of them needs a bound, eviction and revocation (a revoked key would keep the headroom until evicted), and would still count a real key's first call after a restart as anonymous; the forged flood is bounded at 128 in flight per process all the same, and its work is what any forged key costs without the gate.

Everything in the web and API groups is gated as anonymous unless it carries a key, which includes `POST /api/v2/webhooks/github` and the operator's pages (`/admin/*`): the gate runs before the session, so it can't tell an operator. An operator turned away tries again after the `Retry-After`. The webhook stays gated because its signature is checked in the handler, after the body is read, so at the gate it is any anonymous `POST`: a flood of forged ones must be shed like any other. A push turned away is caught up by the scheduled refresh, and GitHub's settings page can redeliver it.
4. **Last, the throttle's 429**, per caller class (`throttle_api`).

A cache hit is served in every shed mode, but past the gate an anonymous caller is turned away before anything is read, a hit included: telling a hit apart would take the reads the gate exists to spare. Over MCP, the `POST /mcp` response carries the same header and the body is unchanged. MCP clients don't show HTTP headers to the model, so an agent sees an ordinary answer.

Two counting notes. In lexical mode a miss is looked up twice, under its key and its degraded key, and `CACHE_HIT`/`CACHE_MISS` count lookups, not requests. A lexical query that no snippet matches by full text answers like the other full-text path: a `404` for the library.

**On Laravel Cloud.** Cloud's HTTP autoscaling counts Laravel Rust at 373 in-flight requests per vCPU (its compute docs), so `SHED_MAX_INFLIGHT` (64) turns anonymous callers away long before Cloud adds a replica. That is intended: Postgres, not web compute, is the bottleneck. Every request past the gate holds or waits for a database connection: the session, the key, the throttle's count (the cache store is the database), the served version, the cache read and the ranking query. One Serverless Postgres serves every replica, so a new replica adds web compute and more connections waiting on the same database, not answers. The gate counts per process, so N replicas let in N × 64. Size `SHED_MAX_INFLIGHT` by what the database answers at once, divided by the replicas, not by the vCPUs.

## Method

`scripts/loadtest.sh <warm|cold|embedder-stalled|flood|all>` runs oha 1.17.0 (`ghcr.io/hatoo/oha`) in Docker against a stack given by URL (`TARGET`, from inside the Docker network `NETWORK`), and writes each scenario's row into the table below. Task 23 runs it through its Cloud-like edge proxy (`CONNECT_TO` points the containers' requests at the proxy container). The script's header lists its settings.

| Scenario | Load | Expected |
| --- | --- | --- |
| `warm` | `REQUESTS` (1000) over 50 distinct queries, about 20 repeats each | hit rate about 95%, no degraded answers, the hit path's latency |
| `cold` | `REQUESTS` queries, every one distinct (the library's words and a random number, so full text matches too) | each a miss and an embedding; lexical answers once more than 2 embeddings overlap |
| `embedder-stalled` | as `cold`, with the embeddings container paused (`docker pause`) | every answer a 200 with `X-Context9-Degraded: lexical`, none waiting past `EMBEDDINGS_QUERY_TIMEOUT_SECONDS`; at most two at a time wait that long, the two holding the permits, and their timeouts trip the p95, so for 30 seconds after none waits |
| `flood-one` | `FLOOD_SOURCES` (8) oha processes of `FLOOD_CONCURRENCY` (16) connections for `FLOOD_SECONDS` (60), 128 in all, sharing one container's address, each forging another `X-Forwarded-For` | one network: about `LIMIT_ANON_PER_MINUTE` (60) 200s a minute, the rest 429, and 503 while more than 64 are in flight. The proxy appends the real address and the app reads the rightmost entry, so the forged ones don't count; if they did, there would be 8 × 60 |
| `flood-many` | `FLOOD_SOURCES` containers of `FLOOD_CONCURRENCY` connections, each its own address, so its own network | 60 a minute each, and 503s for the anonymous callers while more than 64 of the 128 are in flight |

Columns: requests a second (oha's, summed over a scenario's runs); hit rate (the change in `context9_cache_total` on `/metrics` when `METRICS_TOKEN` is set, else `n/a`); p50, p95 and p99 in milliseconds (the worst of a scenario's runs); statuses (oha's, summed); degraded (a curl sampler sends `SAMPLE` (100) requests beside oha, which reads no headers, and counts the header).

Only through the proxy does `flood-many` see many networks. Against a local server without it, every container reaches the app from Docker's gateway, as one network.

## Results

Measured on Task 23's rehearsal stack: TODO(task 23).

| Scenario | Requests/s | Hit rate | p50 ms | p95 ms | p99 ms | Statuses | Degraded (sampled) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| warm | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) |
| cold | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) |
| embedder-stalled | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) |
| flood-one | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) |
| flood-many | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) | TODO(task 23) |
