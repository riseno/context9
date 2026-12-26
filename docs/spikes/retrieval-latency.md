# Retrieval latency spike (T09)

`bench_100k` in `tests/retrieval.rs` (`cargo test --test retrieval bench_100k -- --ignored --nocapture`) seeds one version with 100,000 snippets (random 768-d embeddings, three-word texts from a 40-word vocabulary), runs `query_context` 200 times over five queries, and logs one plan through `auto_explain` (`docker compose logs postgres`). One version holding every snippet is the worst case for the exact vector scan, which reads every embedding of the served generation.

Setup, 2026-12-23: Apple M5 Pro, Docker Desktop (18 CPUs, 8 GB), `pgvector/pgvector:pg17` with default settings and its data on an external drive, embeddings faked (no model time).

| Run | p50 | p95 | max |
| --- | --- | --- | --- |
| Final query (rank after `LIMIT`) | 233 ms | 276 ms | 724 ms |
| First draft (rank before `LIMIT`) | 204 ms | 255 ms | 816 ms |

The two runs are within noise of each other. The first draft ranked all 100k rows before the limit, so it quicksorted them; the final query limits first and gets top-N heapsorts, and computes each distance once.

Plan of the final query (`EXPLAIN ANALYZE, BUFFERS`, query `routing middleware`, 234 ms):

```
Limit (actual time=233.556..233.598 rows=30)
  ->  Sort  Sort Method: top-N heapsort
        ->  Nested Loop  (snippet and document by primary key, 99 loops)
              ->  Hash Full Join  Hash Cond: (nearest.id = fts.id)  (actual time=229.730..229.835 rows=99)
                    ->  WindowAgg -> Limit 50 -> Gather Merge (2 workers)  (actual time=218.160..218.208)
                          ->  Sort  Sort Key: (embedding <=> $1)  Sort Method: top-N heapsort
                                ->  Parallel Seq Scan on snippets  (actual time=2.554..200.514 rows=33333 loops=3)
                                      Filter: embedding IS NOT NULL AND library_version_id = $2 AND generation = $3
                                      Buffers: shared hit=349647 read=53885
                    ->  Hash -> WindowAgg -> Limit 50 -> Sort (top-N heapsort)  (actual time=11.556)
                          ->  Bitmap Heap Scan on snippets  Recheck Cond: (tsv @@ terms)  rows=434
                                ->  Bitmap Index Scan on snippets_tsv_index
```

Findings:

- The vector side is about 90% of the time: a parallel sequential scan that de-TOASTs every 3 KB embedding (about 400k buffers). The full-text side takes 12 ms on the GIN index, and the joins take under 4 ms.
- At M1 sizes (pino has 457 snippets) the scan is negligible. Add an HNSW index (`vector_cosine_ops`) with a version filter when one version passes about 50k snippets, or store `halfvec` to halve the bytes read.
- With the real model, the query embedding costs more than the scan: Ollama on CPU in Docker Desktop took 0.64 s for one short query, measured after warm-up (1.5 s cold). A native Ollama with Metal, or a GPU host, is the lever for end-to-end latency.

## M4: HNSW measured, not added (Task 16, 2026-12-24)

Setup: Apple M5 Pro, Docker Desktop (18 CPUs, 8 GB), `pgvector/pgvector:pg17` with pgvector 1.0.0, whose `hnsw.iterative_scan` is `off`, `relaxed_order` or `strict_order` (the default since 1.0; `hnsw.max_scan_tuples` 20,000, `hnsw.ef_search` 40). The index is `USING hnsw (embedding vector_cosine_ops)` with the defaults (m 16, ef_construction 64), built with `maintenance_work_mem` 256 MB and no parallel workers: a 1 GB build ran the Docker VM out of memory, and parallel workers need more than Docker's 64 MB `/dev/shm`. The machine was never idle: another stack's indexing ran beside every run, with a load average up to 33.

`bench_100k_hnsw` (`tests/retrieval.rs`, ignored; `BENCH_SNIPPETS` sets the size) seeds the bench's version, takes the exact 50 nearest to five axis vectors, times the 200 `query_context` calls, builds the index, takes the 50 nearest again and times again. The 300k row comes from the same seeding and queries run by hand in `psql` (the harness wraps a test in a transaction, and its 300k run outlived the two hours a background job gets); the 100k `psql` row repeats them on the same container for a slope measured one way.

| Snippets in the version | Run | Exact p50 / p95 / max | HNSW p50 / p95 / max | Build | Top-50 recall |
| --- | --- | --- | --- | --- | --- |
| 100,000 | harness, data on tmpfs (2 GB cap) | 271 / 407 / 1,251 ms | 50 / 116 / 181 ms | 428 s | 0.040 |
| 100,000 | harness, data on a volume (2 GB cap) | 712 / 1,561 / 2,992 ms | 54 / 106 / 724 ms | 1,556 s | 0.028 |
| 100,000 | `psql`, the same volume | 189 / 246 / 319 ms | 8.3 / 14 / 37 ms | 349 s (391 MB index) | 0.016 |
| 300,000 | `psql`, the same volume | 574 / 1,565 / 2,491 ms | 4.9 / 20 / 162 ms | 2,546 s (1.2 GB index) | 0.000 |
| 1,000,000 | extrapolated, linearly from the `psql` rows | about 1.9 s / 6.2 s | about 44 ms p95 | about 2.8 h at 256 MB | — |

The recall is the bench's, not the index's: its embeddings are uniform random 768-d vectors and its queries axis vectors, so every snippet is almost equally far from a query and the graph has nothing to follow. On real embeddings the same index finds the exact neighbours: over django's version (10,453 snippets of 12,698 in the eval's table), 50 queries taken from django's own embeddings get a top-50 recall of 0.997 (built in 22 s; an index scan takes 1.5 ms where the exact vector ranking takes 74 ms, `EXPLAIN (ANALYZE, BUFFERS)`, a sequential scan of 69,573 buffers).

The eval with the index in place (`eval/runs/t16-hnsw.json`, against `t16-exact.json` run just before it): hit@5 0.874 → 0.866 and MRR 0.737 → 0.729 overall, from django (hit@5 0.667 → 0.600, MRR 0.552 → 0.487); p50 128 → 102 ms and p95 783 → 464 ms, as the query's embedding takes most of a call.

Verdict (Decision 11: p95 at least halved, top-50 recall at least 0.95, the eval not lower): not met. The bench halves p95 many times over but its recall says nothing; on the corpus that exists, recall is fine but the eval drops and p95 falls by 1.7 times, not 2. The exact scan stays; measure again, with the eval, once a version passes 100,000 snippets of real text (ten times django's): the exact scan's p95 reaches a second at about 200,000 on this machine.
