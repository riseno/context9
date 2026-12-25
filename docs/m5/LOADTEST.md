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
