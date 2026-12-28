# Capacity and cost

What context9 holds on Laravel Cloud and what it costs, from measurements taken on 2026-12-25 with `scripts/capacity.sh` (the seed sample: 2026-12-26) (raw output in `$SCRATCH/context9-m5-capacity/`, kept until the milestone is merged). Every number below is measured, taken from Cloud's published rates (read 2026-12-25, <https://cloud.laravel.com/docs/pricing>, region us-east-1) or marked **assumed**.

**The answer.** Run on **Starter**: one Flex 2 GB App cluster for the web server, both queue workers and the scheduler, and Serverless Postgres from 0.25 CU up to Starter's ceiling of 1 CU, about **$49 a month** after the plan's $5 credits with the seed list, 10,000 queries a day included. The owner decided to seed with `LIBRARY_CAP=300`, and at production's measured size that fits in 1 CU's memory: see [The seeded launch corpus](#the-seeded-launch-corpus). The two do not hold at once unless the database is at 1 CU only when queried: **the $49 prices Postgres at 0.25 CU for 95 % of the month** (1 GiB, which does not hold the corpus), and held at 1 CU so that the corpus stays in memory it is **about $105, over the $60 limit**. How long Cloud keeps it scaled up is not measured. Growth, with Postgres held at 2 CU, is about $222 a month, over the $60 spending limit.

**Warning: with the seed list there is no off-platform backup on Starter.** `backup:run` writes the encrypted dump to the instance's disk, and the dump is about 1.54 GB at production's size and 1.82 GB at the cap; a Flex 2 GiB instance, Starter's largest, has room for about 0.3 GB while it indexes. Point-in-time restore still works, but it is lost with the Cloud account. The owner chose it as the only backup on 2026-12-26. [The choices](#the-off-platform-backup-does-not-fit).

Two findings change the plan's assumptions and are worth reading before the tables:

1. **The exact vector scan is CPU-bound and one 1024-dimension version of 100,000 snippets costs 0.6 s of a CPU.** At the launch corpus's biggest version (django's 10,453 snippets) that is 44 ms at the median and 75 ms at p95 on 1 CU, so launch is comfortable; at 250,000 snippets in one version it is not (below).
2. **Embedding on a CPU is 1.4 snippets a second, not the 50 to 150 PLAN.md §5 assumed.** One million snippets would take 8 days on the self-host profile. The hosted model embeds 23.5 a second and costs $1.30 per million snippets.

## Measured

### Embedding throughput

| Where | Setting | Snippets a second | Source |
| --- | --- | --- | --- |
| Ollama `nomic-embed-text`, 768 dimensions, 1.5 CPUs (the self-host profile, in the rehearsal stack) | batch 1 | 1.28 | `capacity.sh index`: 128 real snippets (title, description and content cut to 6000 characters), 100.4 s |
| | batch 8 | 1.41 | 90.9 s |
| | batch 32 (`EMBEDDINGS_BATCH_SIZE`'s default) | 1.41 | 90.6 s; kept |
| OpenRouter `qwen/qwen3-embedding-8b`, 1024 dimensions (the hosted profile) | one worker, concurrency 2 | 23.5 | E2: 12,698 snippets re-embedded in 9 minutes (`docs/eval/RESULTS.md`) |

Batch size barely matters on this CPU (8 and 32 are equal; 1 is 9 % slower), because the model's time per text dominates, so the default stays 32. The brief asked for a two-hour indexing run over further real libraries beyond the 12 of the eval corpus. At 1.41 snippets a second two hours embed 10,150 snippets, one library of django's size, so the run would have measured the same number again at the cost of the box; it was not made, and the further libraries are not indexed. The 12 eval libraries are the real sample (12,698 snippets).

Hosted cost: E2 re-embedded 12,698 snippets in about 1.65 million tokens for $0.0165, so **130 tokens a snippet, $1.30 per million snippets** (at OpenRouter's $0.01 per million tokens for this model; other upstreams list up to $0.04, so allow $5.20). A query is about 30 tokens (**assumed**: the 381 eval queries cost under $0.001).

### Storage

`capacity.sh storage` on the rehearsal database (12 libraries, 12,698 snippets, nomic at 768 dimensions):

| | Bytes |
| --- | --- |
| `snippets`: heap | 29,237,248 |
| `snippets`: TOAST (content, code, the vectors) | 55,992,320 |
| `snippets`: indexes (full text 10.8 MB, `embed_hash` 14.1 MB, primary key 4.8 MB, version 1.6 MB) | 31,416,320 |
| `snippets`: total | 116,678,656 (9,188 a snippet) |
| The whole database | 129,021,619 (10,161 a snippet) |
| The embedding column alone | 3,076 a snippet (4 × 768 + 4) |

At **1024 dimensions** a vector is 4 × 1024 + 4 = 4,100 bytes, 1,024 more per snippet: **10,212 bytes a snippet in `snippets`, 11,185 for the whole database**. (The backup dump is smaller, 4,516 bytes a snippet at 1024 dimensions: [RESTORE-DRILL.md](ops/RESTORE-DRILL.md).)

Snippets a library (the 12 served versions): minimum 15, **median 117**, p90 638, maximum 10,453, **mean 1,058**. Per library at the mean: 1,058 × 11,185 = 11.8 MB. The eval corpus is picked from popular, documentation-heavy libraries, so the mean is the conservative choice; the median is nine times smaller.

### Query latency

`capacity.sh latency`: synthetic 1024-dimension rows (400 cluster centres with noise, 20,000 texts of about 1.2 KB from a 3,000-word skewed vocabulary), the retrieval query of `src/retrieval/search.rs` (exact vector scan of one version plus full-text candidates, joined) run by `pgbench` inside the database container, 30 seconds a run, 200 distinct query vectors. The container's CPUs and memory are those of Serverless Postgres (1 CU is 1 vCPU and 4 GB; 0.25 CU is a quarter of a vCPU and 1 GB), with `shared_buffers` at a quarter of the memory. It measures the database; the real call adds the query's embedding (hosted: 5-second timeout, typically under 0.5 s) and answers from the cache when it can. "Cold" restarts Postgres first (the Docker VM's page cache stays warm, so cold is optimistic).

**One version holds all the rows** (the worst case: a single library of that size), p50 / p95 in milliseconds, warm:

| Rows in the version | 1 CU, 1 caller | 1 CU, 4 callers | 1 CU, 16 callers | 0.25 CU, 1 caller | 0.25 CU, 4 callers |
| --- | --- | --- | --- | --- | --- |
| 100,000 (732 MB of table) | 601 / 686 | 3,489 / 5,113 | 14,599 / 22,697 | 2,798 / 3,014 † | 10,802 / 16,010 † |
| 500,000 (3.6 GB) | 6,029 / 6,895 | 23,918 / 29,436 | 84,463 / 87,954 | 20,290 / 20,290 | 122,598 / 122,993 |
| 1,000,000 (7.2 GB) | 18,596 / 18,596 | 42,387 / 42,568 | 177,309 / 184,995 | 45,034 / 45,034 | 197,509 / 201,526 |

† with `shared_buffers` at 1 GB instead of 256 MB: a 0.25 CU run at 100,000 rows with the right setting was lost to a script fault, and the 1 GB figure flatters it. The 0.25 CU runs at 500,000 and 1,000,000 rows have 2 to 4 transactions each; read their order of magnitude, not their digits. The p99 of every row is in the raw files.

Cold and warm runs mostly agree within 15 %. The database was OOM-killed once when its container's memory limit was lowered under a running server (a script fault, fixed: `set_size` now stops it first). The scan costs about 5 microseconds of CPU a row at 1 CU while the table fits in memory (100,000 rows: 0.6 s; 500,000: 6 s once pages leave the 1 GB of shared buffers for the OS cache) and about three times that when the table outgrows the 4 GB (1,000,000 rows: 18.6 s). Callers share one CPU, so the time of a caller is the time of one query times the callers.

**A hundred libraries, one table**: the same table with 100 more versions of 10,000 rows added (2,000,000 rows in all, 14 GB), querying one 10,000-row version, warm:

| | 1 caller | 4 callers | 16 callers |
| --- | --- | --- | --- |
| 1 CU p50 / p95 / p99 (queries a second) | 44 / 75 / 138 ms (19.9) | 211 / 306 / 596 ms (16.4) | 1,698 / 2,102 / 4,905 ms (9.3) |
| 0.25 CU p50 / p95 / p99 (queries a second) | 193 / 291 / 486 ms (5.3) | 1,201 / 1,900 / 4,195 ms (3.2) | not run |

The query reads one version through its index, so a version of 10,000 snippets costs the same however many libraries share the table. **Capacity of a database in uncached queries on versions of this size: about 16 a second per CU, 5 a second at 0.25 CU.**

**RAM** (`docker stats` of the database container while it ran): 289 to 324 MiB of the 1 GiB at 0.25 CU with its 256 MB of shared buffers, 750 MiB at 1 GiB of shared buffers; the Cloud-like rehearsal stack at rest and under load: [REHEARSAL.md](m5/REHEARSAL.md) (app 17 MB, worker 11 MB, scheduler 9 MB, on-demand worker 9 MB; Postgres 162 MB, Ollama 349 MB while embedding).

### HNSW at one million rows: the M4 gate

Decision 11 keeps an HNSW index only if p95 is at least 2× lower, top-50 recall is at least 0.95 against the exact scan, and the eval does not drop. The plan's first test is whether the exact scan needs help: **p95 at 1,000,000 rows in one version is 18.6 s on 1 CU, far over 2 s, so the gate applies.**

- **The index cannot be built at 1,000,000 rows here.** The partial expression index the untyped column needs (`((embedding::vector(1024))) WHERE vector_dims(embedding) = 1024`) was built with 8 CPUs and `maintenance_work_mem` of 4 GB in a container of 7 GB; Postgres was OOM-killed after 13 minutes. A graph of 1,000,000 vectors of 1024 float4 values is 4.1 GB before its links, so building it needs more than the 4 GB of a 1 CU database and, on Cloud, a CU range Starter does not have.
- **At 250,000 rows** (the largest build that fit, `HNSW_ROWS=250000`): build 245 s on 8 CPUs with 2 GB of `maintenance_work_mem`, an index of 1,953 MB (the table's heap is 1.5 GB). The planner used it (`EXPLAIN`: `Index Scan using snippets_embedding_hnsw`), once the query orders by `embedding::vector(1024)` and carries `vector_dims(embedding) = 1024`.

  | The vector half alone, 1 CU, 250,000 rows | Exact scan | HNSW |
  | --- | --- | --- |
  | 1 caller | p50 5.9 s, 4.0 to 10.6 s over 12 queries | p50 8 ms, p95 33 ms, p99 107 ms (3,220 queries in 40 s) |
  | 4 callers | 24 s | p50 11 ms, p95 93 ms, p99 142 ms |

  The full query (vector and full-text halves) with HNSW still measured p50 2.0 s and p95 19.8 s at 1 CU, and p50 0.6 s at 0.25 CU: **the full-text half dominates once the vector half is an index scan**, and in this data it dominates unfairly. The synthetic words are a skewed vocabulary, so one of the 200 queries matches over 100,000 of the 250,000 rows (the average is 2,273), and ranking them takes 20 s; a real question is an AND of terms that rarely matches a tenth of a library. Full-text alone took 215 ms on average at 1 CU. The same inflation sits in the p95 and p99 of the exact-scan tables above, a few seconds at most at 100,000 rows; their p50 is the vector scan.

- **Recall**: 0.102 on the synthetic data, which says nothing about the index (the vectors are noise around 400 centres, so a point's neighbours are barely closer than strangers; the M4 spike's uniform random vectors gave 0.04). On real embeddings it is **0.996**: 50 queries taken from `/django/django`'s own qwen3 vectors (1024 dimensions, 10,453 snippets in a table of 12,698), top-50 against the exact order, on the eval copy with the expression index built (`enable_indexscan` off for the exact side).
- **The eval, no drop**: with the query patched to the expression (`embedding::vector(1024) <=> …`, nothing else), three `eval:run`s against the same index, on the 113 of 127 questions whose query embedded in every run (the provider's latency was high that hour and a run fell back to full text on a few queries; those are left out of every row), against two runs of the unpatched binary and the three of the no-prefix variant in RESULTS.md:

  | | hit@5 | hit@10 | MRR |
  | --- | --- | --- | --- |
  | Exact scan, 5 runs | 0.903 to 0.912 | 0.938 | 0.729 to 0.742 |
  | HNSW, 3 runs | 0.903 to 0.912 | 0.938 | 0.735 to 0.741 |

  The planner used the index for django (10,453 of 12,698 rows) and the version's own btree for the small libraries, so the sensitive library was exercised. M4 saw a drop (hit@5 0.874 to 0.866) with a plain index at 768 dimensions; with the expression index at 1024 there is none beyond the noise between exact runs.

So the gate passes at 250,000 rows and on the real corpus: p95 is 300× lower, recall 0.996, the eval flat.

The verdict is therefore **not adopted**: **not adopted now, with a recipe for when it is.** Nothing launches that needs it: the biggest version of the launch corpus is django's 10,453 snippets, 75 ms at p95 on 1 CU, and the index costs 1.95 GB of storage per 250,000 vectors (more than the table) and a query change. The 1 CU box cannot build it for a version of 1,000,000 vectors (7 GB OOM-killed it), and the gate's 1,000,000-row number is therefore the exact scan's alone, 18.6 s. **Adopt it when one version passes 100,000 snippets** (the trigger in the table below, reachable only with `INGEST_MAX_LIBRARY_SNIPPETS` raised past its default of 100,000): build `CREATE INDEX snippets_embedding_hnsw ON snippets USING hnsw ((embedding::vector(1024)) vector_cosine_ops) WHERE vector_dims(embedding) = 1024` with `maintenance_work_mem` of about 8 KB per vector (2 GB for 250,000) and `max_parallel_maintenance_workers` set, on a database that has that memory (Growth's 4 CU), change the ranking query as in the eval run above (two lines in `src/retrieval/search.rs`; the `ponytail` comment there points here), and have the server's connections run with iterative scan on, set explicitly (`hnsw.iterative_scan = relaxed_order`; pgvector 0.8 or newer, where 0.8.x leaves it off by default), and `hnsw.ef_search` at least `RETRIEVAL_CANDIDATES` (100): with it off a version that is 10 % of the table gets about 5 of its 50 nearest rows (next section). The recall and eval above were measured where the version was 82 to 100 % of the rows. Then run the eval again with the real corpus at that size before shipping. The index serves one dimension; a model switch needs a second index and its own `WHERE`.

#### A version that is a small share of the table

The version filter applies after the index scan, so `hnsw.ef_search` rows (40 by default) are all the scan looks at, whatever version they belong to. Measured by `bench_small_share_hnsw` (M6): 200,000 clustered synthetic vectors of 1024 dimensions (400 clusters near a 24-dimensional subspace, so that the unfiltered index finds its neighbours) across 20 versions, one holding 10 % of the rows and one 1 %; pgvector 1.0.0 on PostgreSQL 17, 1 GB of shared buffers, the index built in 109 s with 1 GB of `maintenance_work_mem`. Recall is the top 50 of the index against the top 50 of an exact scan, over 50 queries taken from the version's own rows (the whole-table row uses the 10 % version's queries).

| Recall@50 (rows returned of 50) | off, `ef_search` 40 | off, 100 | `strict_order`, 40 (the 1.0 default) | `strict_order`, 100 | `relaxed_order`, 100 |
| --- | --- | --- | --- | --- | --- |
| Whole table (control) | 0.784 (40) | 0.999 (50) | 0.976 (50) | 0.999 (50) | 0.999 (50) |
| 10 % version | **0.103** (5.2) | **0.214** (10.7) | 0.954 (50) | 0.967 (50) | **0.983** (50) |
| 1 % version, the planner's choice: exact scan of the version | 1.000 (50) | 1.000 (50) | 1.000 (50) | 1.000 (50) | 1.000 (50) |
| 1 % version, index forced | 0.028 (1.4) | 0.042 (2.1) | 0.863 (50) | 0.868 (50) | 0.943 (50) |

"Off" is how pgvector behaved before 1.0: 0.8.x has iterative scans but leaves them off, and older versions have none. pgvector 1.0.0 turns them on (`pg_settings` on the measured database: `boot_val` of `hnsw.iterative_scan` is `strict_order`).

- **Iterative scan must be on, set explicitly** so that the database's pgvector version does not decide it. With it off, a larger `ef_search` alone does not restore recall.
- **Recommended: `relaxed_order`**, with `ef_search >= RETRIEVAL_CANDIDATES` (100). It recalled more than `strict_order` (0.983 against 0.967 at 10 %, 0.943 against 0.868 with the 1 % index forced) at about the same latency: p50 3.6 to 4.2 ms against 3.8 to 5.6 ms for the 10 % version, 49 ms against 56 ms for the forced 1 %. The ranking query ranks by distance again after the scan, so results slightly out of order do not matter to it.
- **The 1 % version never reached the index**: the planner read its 2,000 rows through the version's btree and sorted them (p50 11 to 13 ms). The forced row (`enable_sort` and `enable_seqscan` off) shows what it would get if the planner did choose the index, at a p50 of 49 to 56 ms with iterative scan on. Shares between 1 % and 10 % were not measured.
- **Iterative scan stops at `hnsw.max_scan_tuples`** (20,000 by default): by arithmetic, a version under 0.5 % of the table cannot collect 100 candidates through the index. Not measured.
- These shares are the unfavourable case: a row's cluster was drawn apart from its version. Libraries on different topics may keep more of their own neighbours; that was not measured, nor was this table with real embeddings.
- The bench asks for 50 rows; the ranking query asks for `RETRIEVAL_CANDIDATES` (100). Latencies are p50 of 50 queries after one untimed pass.
- **Before adopting**, check the database's pgvector: `SELECT extversion FROM pg_extension WHERE extname = 'vector'` must say 0.8 or newer. Cloud's version has not been checked (the owner's step).

To run it again, against a throwaway database (the test wipes it) with `--shm-size 2g`: `DATABASE_URL=... cargo test --test retrieval bench_small_share_hnsw -- --ignored --nocapture` (`BENCH_SNIPPETS` changes the row count).

## The library count, with the arithmetic

A box holds `min(storage budget, the latency bound, RAM, indexing time)` libraries. At the mean library of 1,058 snippets, 11,185 bytes each (1024 dimensions), 11.8 MB:

| Bound | 0.25 CU (1 GB) | 1 CU (4 GB, Starter's ceiling) | 4 CU (16 GB, Growth's default ceiling) |
| --- | --- | --- | --- |
| Storage, at $0.50 a GB-month | no cap: 1,000 libraries are 11.8 GB, $5.90 a month | the same | the same |
| Latency of one version (p95 under 2 s, one caller) | 65,000 snippets in the biggest version (from 291 ms at 10,000 and 3.0 s at 100,000) | about 100,000 (0.69 s measured there). A straight line to 6.9 s at 500,000 would say 185,000, but the exact vector scan alone took 5.9 s at p50 at 250,000 rows (below), so nothing past 100,000 is shown to hold it | about 1,000,000 (4× the CPUs; unmeasured) |
| Memory (the pages queried should stay cached; the 1,000,000-row table, 7.2 GB, ran 3× slower than the 500,000-row one on 4 GB) | 1 GB ÷ 11,185 B = 96,000 snippets = **about 90 libraries** | 4 GB ÷ 11,185 = 384,000 snippets = **about 360 libraries**; the measured edge is between 500,000 rows (3.6 GB, fits) and 1,000,000 (7.2 GB, does not) | 16 GB ÷ 11,185 = 1.5 million = about 1,400 libraries |
| Indexing time, hosted (23.5 a second) | 1,058 ÷ 23.5 = 45 s a library, 80 libraries an hour | the same | the same |
| Indexing time, Ollama (1.41 a second) | 750 s a library, 4.8 libraries an hour: 100 libraries take 21 hours, 500 take 4.3 days | the same | the same |

The memory bound is the one that binds: **about 360 libraries on 1 CU, 90 on 0.25 CU**, if every library is queried evenly. Queries are skewed in practice (a few popular libraries get most of them), so the hot set is smaller than the whole corpus, but nothing measured here says by how much, so the cap uses the even case. These are at the eval corpus's 1,058 snippets and 11,185 bytes; production's own are in [The seeded launch corpus](#the-seeded-launch-corpus), which puts the cap of 300 at 69 % of 1 CU. Use `LIBRARY_CAP=60` while the database is held at 0.25 CU. On-demand libraries have their own share of it, `ONDEMAND_LIBRARY_CAP` (100 by default), so lookups never fill the cap: past either figure a new lookup is turned away, and an approval is turned away only when `LIBRARY_CAP` libraries other than on-demand ones are held (an approved library counts among those, not in the share). Operator-added libraries are never refused. The total can therefore pass 300, to 400 at most through lookups and approvals, only when the operator and the approvals hold 300 themselves. `context9_libraries` is the gauge, and the RUNBOOK says what to do on the alert.

## The seeded launch corpus

**Decided by the owner:** `LIBRARY_CAP=300`, `SEED_RESERVE` 40, so the seeder stops at **260** libraries held (the option table calls this seed 260). **By the arithmetic below it now fits in the memory of 1 CU**, at production's own bytes a snippet: 58 % of 4 GiB where seeding stops, 69 % with the cap full. The M6 estimate here said it did not (104 %).

Where each figure comes from: **production** (read on 2026-12-27 at the seed pause, on the M6 build), **measured** (on a scratch database, a sample or a rehearsal, not production), **computed** (arithmetic on the two), **priced** (Cloud's rates below) or **assumed**. Figures kept from the M6 sample of 25 libraries are labelled so.

### Production's numbers

| | Value | Source |
| --- | --- | --- |
| Snippets | 339,954 | production |
| Database | 2,498 MB, of which `snippets` 2,481 MB with 178 MB of indexes | production |
| Bytes a snippet, whole database | **7,350** (2,498 MB ÷ 339,954, reading MB as 10^6 bytes; if the figure was `pg_size_pretty`'s, which counts 2^20, it is 7,705, and every memory share below is 5 % higher) | computed |
| Served seed libraries, and their snippets | 172, 336,543: **1,957 a library** before pruning | production |
| Owner packages, and their snippets | 44, 3,411 | production |
| Changelog and release-note snippets among the seeded | 57,027 (16.9 %) | production |
| Largest | ruff 46,586, fastapi 20,621, next.js 14,676 | production |
| `shared_buffers` | 128 MB; the CU's memory and its scaling were not read | production |

The M6 figures these replace: 11,185 bytes a snippet (the eval corpus) and 1,543 snippets a library (the M6 sample of 25).

### After pruning

M7 caps each library's release history at 40 snippets (the three newest `releases/X.Y` notes stay whole) and leaves translated pages out; `library:prune-history` and `library:prune-translations` apply both to what is stored ([LAUNCH-M7.md](ops/LAUNCH-M7.md), the deployer's). On a scratch database of 17 versions, not production, they took 48,712 snippets to 18,629 ([PRUNE-MEASURED.md](m7/PRUNE-MEASURED.md), measured).

| Removed from production | Snippets | Source |
| --- | --- | --- |
| Release history | about 50,147: the 57,027 less 172 × 40. An estimate, not a bound: the three whole feature notes stay too (django keeps about 112 more), the 40 are per version, and a library with fewer than 40 loses none | computed |
| Translated pages | 17,846, fastapi's alone (20,637 to 1,962 with both prunes, on the sample). The other production libraries were not measured | measured |
| **Left** | **271,961**, of which the seeds 268,550: **1,561 a seed library** | computed |

A delete gives the disk nothing back: the database stays about 2.50 GB, and new rows reuse the room, until `VACUUM (FULL) snippets` (then about 2.00 GB, computed).

### Both options

1 CU is 4 GiB = 4,294,967,296 bytes, **584,349 snippets** at 7,350 (computed). The libraries held include the 44 owner packages. Each library not yet seeded is **assumed** to be of the seeded mean, 1,561.

| | (a) seed 260, `LIBRARY_CAP=300` (**decided**) | (b) seed 300, `LIBRARY_CAP=340` |
| --- | --- | --- |
| Seed libraries where seeding stops | 216 | 256 |
| Snippets there, pruned | 340,645: 2.50 GB, **58 %** of 1 CU | 403,027: 2.96 GB, **69 %** |
| Snippets at the full cap, pruned | 403,085: 2.96 GB, **69 %** | 465,467: 3.42 GB, **80 %** |
| At the full cap, not pruned (1,957 a library) | 504,342: 3.71 GB, **86 %** | 582,622: 4.28 GB, **100 %** |
| The 40 reserved places all at `ONDEMAND_MAX_SNIPPETS` (5,000), pruned | 540,645: 3.97 GB, 93 % | 603,027: 4.43 GB, 103 % |
| Hosted indexing of the 44 or 84 libraries still to seed (23.5 a second, measured) | 68,684 snippets, 49 min | 131,124 snippets, 1.6 h |
| OpenRouter for them ($0.48 for production's 336,543 seeded snippets: $1.43 a million) | $0.10 | $0.19 |
| A month on Starter (below), Postgres at 0.25 CU for 95 % of it (**assumed**; held at 1 CU, about $105) | **about $49** | about $49 |
| One backup dump (4,516 B a snippet, measured on the eval corpus) | 1.82 GB at the cap | 2.10 GB |

Seeding all 260 or all 300 entries of the list, owner packages on top, would be 409,271 snippets (3.01 GB, 70 %) or 471,711 (3.47 GB, 81 %), and needs `LIBRARY_CAP` 344 or 384.

The month, from the launch table below with the corpus swapped in: (a) its $52.19 of usage, less $0.89 of storage and history for 100 libraries, plus 2.96 GB × ($0.50 + $0.25) = $2.22 and $0.04 more refresh embedding = $53.56, less $5 credits = $48.56. (b) 52.19 − 0.89 + 3.42 × 0.75 + 0.05 = $53.92, less $5 = $48.92. Both stay under the $60 spending limit. Neither pays for bucket storage, because on Starter no dump of this size is written (next).

The seeder also stops on size: `SEED_MAX_DB_BYTES=3865470566` (90 % of 4 GiB) is 525,915 snippets, about 334 seed libraries at 1,561 ([RUNBOOK.md](ops/RUNBOOK.md#seeding)). The 128 entries still waiting may not look like the 172 served: one library of ruff's 46,586 snippets is 0.34 GB.

### The off-platform backup does not fit

`backup:run` (`deploy/backup.sh`) writes one encrypted dump to the disk of the instance that runs the scheduler, then uploads it. An instance has 512 MB of disk for each 1 GB of memory, and [RESTORE-DRILL.md](ops/RESTORE-DRILL.md) takes 300 MB for the application and 400 MB for two clones (**assumed**, not measured on Cloud).

| Corpus (pruned) | Snippets | One dump |
| --- | --- | --- |
| Production at the seed pause, not pruned | 339,954 | 1.54 GB |
| 260 held, where seeding stops | 340,645 | 1.54 GB |
| The cap of 300 | 403,085 | 1.82 GB |

| Instance for the scheduler's cluster | Largest corpus it can back up while indexing | With no clone on disk | Priced, 672 hours |
| --- | --- | --- | --- |
| Flex 2 GiB (the recommended; Starter's largest) | about 66,000 snippets (42 libraries at 1,561) | about 155,000 (99) | $24.00 |
| Pro 4 GiB (needs Growth) | about 288,000 (184) | about 376,000 (241) | 672 × $0.047619 = $32.00 |
| Pro 8 GiB (needs Growth) | about 730,000 (468) | about 817,000 (523) | 672 × $0.095238 = $64.00 |

(Pro rates: Cloud's pricing page, us-east-1, read 2026-12-26.) A dump that does not fit fails, `backup:run` exits non-zero and `backup_failed` is raised. The first backup of GO-LIVE step 8 runs on an empty database and succeeds, so it does not show this. The choices:

- **Growth with a Pro 8 GiB `indexing` cluster** (the one that runs the scheduler): $40 a month more than Flex 2 GiB, $262 in all (below). Pro 4 GiB is not enough for the cap.
- **Leave `snippets`' data out of the dump** (a few megabytes then) and re-index every library after a restore: 403,085 snippets are 4.8 h hosted and $0.58, plus fetching. `deploy/backup.sh` has a fixed list of excluded tables and no setting for it, so this is a change to the script, not made.
- **Run `deploy/backup.sh` on a machine of your own** with the disk, on your own schedule: it needs `DATABASE_URL`, the bucket's variables and the public key, and no code change. That Cloud's database can be reached from outside Cloud is **not verified**.
- **Point-in-time restore only** (**chosen** on 2026-12-26; `BACKUP_S3_ENDPOINT` is unset in production): no cost, and losing the Cloud account loses the database; it can be rebuilt from the seed list, but not what people added (API keys, reports, submissions).

### What the owner can do about the memory

Nothing is needed for memory by the arithmetic above, if Cloud scales the database to the CU that holds the corpus when it is queried (the bill then rises with the hours it stays there). These stay as the levers if the corpus turns out larger. A month after credits; **anything over $60 needs the Cloud spending limit raised first** (GO-LIVE step 5).

| Option | What it gives (computed) | A month | What it costs besides money |
| --- | --- | --- | --- |
| Keep (a) on Starter, 0.25 to 1 CU | 69 % of 1 CU at the cap, pruned | about $49 | nothing |
| Run the two prune commands, then `VACUUM (FULL)` | about 68,000 rows freed, the database about 2.00 GB | the same | a lock on `snippets` while it vacuums, and about 2 GB more restore history for its 7-day window (the table is written again) |
| Starter, Postgres held at 1 CU | only stops autoscaling from shrinking the memory | **about $105, over the limit**: 730 × $0.106 = $77.38 of compute instead of $22.25 | |
| Growth, Postgres held at 2 CU (8 GB; Starter stops at 1) | 1.17 million snippets | **about $222, over the limit** ($262 with the Pro 8 GiB cluster for backups) | the $20 plan |
| `halfvec`, or 512 dimensions: about 5,300 bytes a snippet | 810,000 snippets in 1 CU | about $49 | `halfvec` is a code change; `EMBEDDINGS_REQUEST_DIMENSIONS=512` means embedding all again. Retrieval quality with either is not measured |

**The Growth figure** was computed for the M6 estimate's corpus (4.49 to 5.18 GB): the launch table's Growth $91.19 of usage, less $0.89, plus 5.18 GB × $0.75 = $3.89 and $0.05 of embedding = $94.24; Postgres 730 × 2 × $0.106 = $154.76 in place of $22.25 = $226.75; less $5 = **$222**. At today's size the storage is under $2 less.

**Autoscaling.** A database at 0.25 CU has 1 GiB, which is 146,000 snippets: production is past that now, so every "fits" above assumes Cloud scales the database up when the working set needs it (**assumed**; not measured on Cloud).

### If the database outgrows memory

**Slower, not failing**, as far as it was measured. A query reads one version through its index, so only what is queried has to be in memory: on 1 CU a table of 14 GB, 3.5 times the memory, answered for one warm 10,000-snippet version in 44 ms (p50; p95 75 ms). A single version of 7.2 GB ran 3 times slower than the fits-in-memory rate, without errors. **Not measured:** the first read of a library that is not in memory, from Cloud's storage, and indexing into such a database. The web server cancels a statement after `DB_WEB_STATEMENT_TIMEOUT_MS` (8 s). Since M7 a cancelled ranking is run once more by full text alone ([FASTAPI-500.md](m7/FASTAPI-500.md)); if that fails too, `/api/` answers `503 timeout` and MCP `The library is busy; try again`.

**Raise Postgres** (Growth, after raising the spending limit) when the database passes 4.3 GB (1 CU's memory) **and** uncached `/api/v2/context` p95 is over **1.43 s**, production's measured figure on the M6 build, **and** the `sql` phase of `Server-Timing` is what grew. The 1 s line this document had is already passed at 2.5 GB, and the M7 rehearsal puts most of it in the query's embedding call, which more Postgres does not shorten: warm p95 0.7 to 3.3 s across sizes and CPUs, measured, not production ([LATENCY.md](m7/LATENCY.md)). The 1 s target is not shown to be reached.

## What it costs on Laravel Cloud

Rates from Cloud's pricing page (us-east-1, 2026-12-25): Flex compute $0.00893 an hour per 512 MiB (1 GiB $0.01786, 2 GiB $0.03571, each with 1 vCPU), billed per second and capped at 28 days, **672 hours**, per replica a month; Serverless Postgres compute **$0.106 per CU-hour** (a CU is 1 vCPU and 4 GB), storage **$0.50 per GB-month**; extra bandwidth $0.10 per GB; Starter $5 a month and Growth $20, each with $5 of usage credits; Starter's Postgres reaches 1 CU and Growth's 4. The other regions on the page are priced about 17 % higher. The history storage of point-in-time restore has **no published rate** (**assumed**: $0.10 to $0.35 per GB-month, as RESTORE-DRILL.md derives from Neon's).

**Always on.** Scale to zero is off for both plans (LARAVEL-CLOUD.md): a sleeping App cluster would stop the queue workers, and the workers' polling keeps Postgres awake anyway, so every resource below bills its 672 hours.

These lines price the corpus PLAN.md first planned; the seeded one is [above](#the-seeded-launch-corpus).

**The launch corpus (a):** 100 libraries × 1,058 snippets = 105,800 snippets; 105,800 × 11,185 B = 1.18 GB.
**(b)** the same plus **10,000 queries a day**, 300,000 a month.

| Line | Arithmetic | Starter | Growth |
| --- | --- | --- | --- |
| Plan | listed fee | $5.00 | $20.00 |
| App cluster | Starter: Flex 2 GiB, 672 × $0.03571 (web, both workers and the scheduler; 2 GiB for the 1 GB of disk the clones need: LARAVEL-CLOUD.md). Growth: Flex 1 GiB web, 672 × $0.01786 | $24.00 | $12.00 |
| `indexing` worker cluster | Growth only: Flex 2 GiB, 672 × $0.03571 | n/a | $24.00 |
| `ondemand` worker cluster | Growth only: Flex 1 GiB, 672 × $0.01786 (2 GiB, $24.00, if its 512 MB of disk runs out) | n/a | $12.00 |
| Postgres compute | 0.25 CU minimum: 730 h × $0.106 × 0.25 = $19.35 (**assumed** 730 hours: the 672-hour cap is Flex compute's, and none is published for Serverless Postgres), plus headroom, **assumed** 1 CU for 5 % of the month: 36.5 h × 0.75 CU × $0.106 = $2.90 | $22.25 | $22.25 |
| Postgres storage | 1.18 GB × $0.50 | $0.59 | $0.59 |
| Point-in-time history | 1.18 GB × $0.10 to $0.35 (**assumed**; the middle, $0.25 here) | $0.30 | $0.30 |
| Bandwidth | answers at 20.9 KB (`/django/django`, measured) × 300,000 = 6.3 GB, plus one 478 MB dump a day = 14.3 GB, against 200 GB (Flex 2 GiB) or 100 GB (Flex 1 GiB) for 672 hours of the App cluster | $0.00 | $0.00 |
| Embedding, one-off | 105,800 × 130 tokens = 13.75M tokens × $0.01 per million | $0.14 once | $0.14 once |
| Embedding, monthly | refresh churn **assumed** 10 % of the corpus: 1.375M tokens = $0.014; queries: 300,000 × (1 − 0.55 cache hits, the load test's) = 135,000 × 30 tokens = 4.05M tokens = $0.04 | $0.05 | $0.05 |
| Backup bucket | R2's free tier (RESTORE-DRILL.md); a 478 MB dump needs more disk than Starter's instance has while it indexes ([above](#the-off-platform-backup-does-not-fit)) | $0.00 | $0.00 |
| **Usage and fees** | sum | **$52.19** | **$91.19** |
| Less the plan's credits | | −$5.00 | −$5.00 |
| **A month** | | **about $47** | **about $86** |

**(a) without the queries** is $0.04 less (no query embeddings): the bill is fixed compute, not traffic. **The queries cost nothing extra** at this volume: 300,000 queries a month are 0.12 a second on average. Taking the peak at ten times the mean (1.2 a second) and no cache hits at all, that is 1.2 of the 5 uncached queries a second a 0.25 CU database answers, so the database holds the launch load without autoscaling, and the headroom line above is for indexing and bursts.

**The verdict: Starter.** Growth costs $39 a month more for two things the launch does not need: an on-demand lookup flood that cannot share a CPU with the web server (the app's own caps, [SECURITY-MODEL.md](SECURITY-MODEL.md), already bound it), and a Postgres ceiling of 4 CU. Move to Growth on a trigger below, not before.

**Limits to set.**
- **On Cloud:** a spending limit of **$60** a month on Starter (the $53.56 of usage with the seed list, [above](#both-options), plus 10 % margin; Cloud's own Billing page, "Spending limits"). Any option over $60 needs it raised first.
- **On the OpenRouter key:** a credit limit of **$30**, sized as what the app's caps let a hostile caller spend in a day times the days until you notice, not as the expected spend ($0.14 once, then $0.05 a month). At $0.04 per million tokens, the dearest upstream listed for this model:

  | What the caps allow a day | Tokens | Dollars |
  | --- | --- | --- |
  | Query embeddings: `QUERY_EMBED_TOKENS_PER_DAY` | 2M | $0.08 |
  | On-demand libraries: `ONDEMAND_GLOBAL_PER_DAY` 30 lookups × `ONDEMAND_MAX_SNIPPETS` 5,000 × 1,500 tokens (a snippet at the 6,000-character embed cap) | 225M | $9.00 |

  Three days of that is $27. (The first day after a quiet one may pass up to 60 lookups.) No app cap bounds the total over many days: since M7 a failed first run holds no place, so `ONDEMAND_LIBRARY_CAP` bounds the libraries held, not what was ever embedded. The daily quotas bound the rate, and the key's credit limit the total. At the measured $0.01 the same $30 lasts four times as long. Index runs are outside the query budget, so queries never take the operator's share of it; a refresh re-embeds only what changed, but a hostile repository that rewrites its docs daily is re-embedded at each refresh. What says you should look is OpenRouter's **low balance alert** (every plan, by email): load $30 of credits with auto top-up off and set the alert at $25. The per-key spend alert would say the same, but needs a Business plan.

## Growth triggers

Each is a number the owner can watch; the first to fire decides.

| Signal | Value | Do |
| --- | --- | --- |
| `context9_libraries` | 285 (15 places left under the cap) | decide: raise `LIBRARY_CAP` and Postgres on Growth, or stop adding libraries |
| Largest version of any library | 100,000 snippets (a query costs 0.6 s of a 1 CU CPU there); `INGEST_MAX_LIBRARY_SNIPPETS` is 100,000 by default, so this fires only after you raise that cap | measure HNSW again with the eval (see above; it needs iterative scan set explicitly, `relaxed_order`), or `halfvec` |
| Postgres at the 1 CU ceiling | CPU at 1 CU sustained, or `/api/v2/context` uncached p95 over 1.43 s with `sql` the part that grew | Growth, 2 to 4 CU: uncached queries over 10 a second sustained (two thirds of 1 CU's 16 a second; 864,000 a day) |
| Database size | 4.3 GB (1 CU's memory, about 370 seed libraries at 1,561 and 7,350 B) | watch p95; over 1.43 s, Growth ([above](#if-the-database-outgrows-memory)) |
| Database size | 8 GB on Starter (about 690 libraries at 1,561) | Growth |
| Backup dump | 1.43 GB a day (about 316,000 snippets, passed at the seed pause; backups are off) | R2's free 10 GB with 7 days stops fitting; RESTORE-DRILL.md has the choices |
| Worker disk | an index run failing with "no space left" | give that cluster the next size up (LARAVEL-CLOUD.md) |
| OpenRouter spend | the low balance alert, or $5 in a month | find the cause (a re-embed loop, a flood) before raising it |

## If the corpus grows ten times

1,000 libraries, 1.06 million snippets, 11.8 GB:

- **Storage**: 11.8 GB × $0.50 = $5.90 a month, plus history $1.2 to $4.1. Not the problem.
- **Memory**: 11.8 GB of hot set means **4 CU (16 GB)**, which is Growth's default ceiling: Postgres 4 CU for 730 hours is 730 × 4 × $0.106 = **$310 a month**, or under half of that if autoscaling keeps it at 1 CU outside peaks (**assumed** 30 % of hours at 4 CU: 219 h × 4 × $0.106 + 511 h × 1 × $0.106 = $147 a month). The total for Growth is then about $20 + $48 (clusters) + $147 to $310 (Postgres) + $8 (storage and history) = **$223 to $386 a month** before credits.
- **Latency**: versions stay near 10,000 snippets, so a query stays at 44 ms; one version of 1,000,000 would not (the index cannot be built on this box; see above), so cap a single library's size (the ingest caps already do).
- **Indexing**: 1.06 million × 130 tokens = 138M tokens = **$1.38** and 1,060,000 ÷ 23.5 = 12.5 hours hosted; on Ollama 8.7 days. The dump is 4.8 GB a day, 33 GB over 7 days, which costs 23 GB × $0.015 = $0.35 a month beyond R2's free tier.
- **The levers before paying for 4 CU**: `halfvec` storage halves the vector bytes (4,100 to 2,052 per snippet, so 11,185 to 9,137 for the whole database: the heap and indexes dominate less than one expects, so it saves 18 %, not half); a smaller `EMBEDDINGS_REQUEST_DIMENSIONS` (the model supports 256 to 4096: 512 halves the vector and the scan, at an eval cost nobody has measured); dropping the long tail of libraries nobody queries.
- **Self-hosting this corpus**: a free-tier ARM VM with 24 GB of memory holds 11.8 GB of hot set in RAM at no charge; its CPU is not measured here, so the scan times above scale by an unknown factor.

## If embedding stays at 1.4 snippets a second (decision 12)

On the self-host profile one box needs 21 hours for 100 libraries and 4.3 days for 500. The options, with their costs:

| Option | Cost | Time for 100 libraries |
| --- | --- | --- |
| The hosted model on OpenRouter (the Cloud profile) | $0.14 | 75 minutes (105,800 ÷ 23.5 = 4,500 s) |
| A seed corpus embedded hosted on any machine, then restored (`pg_restore` of a dump, as RESTORE-DRILL.md) into the self-host box. The vectors must be those the box will query with: a self-host box on nomic at 768 cannot use qwen vectors, so this serves a self-host that chose the hosted model | $0.14 | 75 minutes, then a restore of minutes |
| A smaller launch corpus: 25 libraries (26,450 snippets) | $0 | 5.2 hours on Ollama |
| `halfvec` storage | none | does not change embedding time, only storage and scan bytes |
| A paid CPU box with more cores (Ollama scales with them; unmeasured here) | from about €10 a month | unknown; measure with `capacity.sh index` on it |

## How to reproduce

```
deploy/rehearse.sh up                     # the rehearsal stack (docs/m5/REHEARSAL.md)
scripts/capacity.sh index                 # embedding throughput at batch 1, 8, 32
scripts/capacity.sh storage               # bytes a snippet and a library
scripts/capacity.sh latency               # synthetic rows to 1M; hours; needs ~20 GB of disk under $OUT
scripts/capacity.sh hnsw                  # the M4 gate on the 1M-row version (HNSW_ROWS, HNSW_MWM, HNSW_SHM)
scripts/capacity.sh <mode> --dry-run      # what a mode would do
```
