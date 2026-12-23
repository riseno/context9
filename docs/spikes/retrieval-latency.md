# Retrieval latency spike (T09)

`bench_100k` in `tests/retrieval.rs` (`cargo test --test retrieval bench_100k -- --ignored --nocapture`) seeds one version with 100,000 snippets (random 768-d embeddings, three-word texts from a 40-word vocabulary), runs `query_context` 200 times over five queries, and logs one plan through `auto_explain` (`docker compose logs postgres`). One version holding every snippet is the worst case for the exact vector scan, which reads every embedding of the served generation.

Setup, 2026-12-23: Apple M5 Pro, Docker Desktop (18 CPUs, 8 GB), `pgvector/pgvector:pg17` with default settings and its data on the T9 drive, embeddings faked (no model time).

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
