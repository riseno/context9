# Where an uncached context request spends its time

Production, 2026-12-27: uncached p95 1.43 s, cold p95 6.0 s. This is a rehearsal of it, not a
measurement of production: the [deployer's measurement](#deployers-measurement) is still to run.

## Short answer

- **The query embedding call** is most of the time for one warm caller and nearly all of the tail:
  p50 0.3 to 0.5 s, p95 0.6 to 3 s through the server, and in one window 9 of 80 direct calls took
  over 5 s.
- **SQL** (the exact vector scan) is large only on 0.25 CPU. There it, not the embedding, is most of
  the time of a cold call (p50 545 and 679 ms against 270 and 303) and of four callers at once.
- **Ranking** (under 2 ms) and **cache** (p50 under 15 ms with one caller) are cleared.

## Setup

- Server: a release build of `b1cc600` (M7, with the [vector scan fix](FASTAPI-500.md)) on an
  Apple-silicon Mac, `CACHE_STORE=database`, `APP_ENV=local`, otherwise the hosted profile's
  embedding settings (5 s query timeout).
- Postgres: one `pgvector/pgvector:pg17` container with `shared_buffers=128MB`, at 0.25 CPU and
  1 GB, or 1 CPU and 4 GB, in a 2-CPU Docker VM, its data on an external SSD. A plain container,
  as in FASTAPI-500.md, not `deploy/rehearse.sh`, whose stack is nomic at 768 dimensions.
- Data: the M7 eval dump padded to 341,000 snippets and 2.3 GB (production: 340k, 2.5 GB). The
  "10,000" library is `/django/django` as indexed (10,453 snippets); the "20,000" one is synthetic,
  django's snippets twice over (20,444). **Every stored vector is random** (1024 dimensions), which
  costs the exact scan the same as a real one and says nothing about ranking quality.
- Query embeddings: real, `qwen/qwen3-embedding-8b` on OpenRouter, from this machine. Production
  calls it from another region, so its embedding times are its own.
- Numbers are p50 / p95 in ms. Percentiles of different phases do not add up to the total's.

## Phase tables

**Warm, one caller** (`scripts/latency-probe.sh`, 40 calls each):

| library, Postgres | total | cache | embed | sql | rank |
| --- | --- | --- | --- | --- | --- |
| 10,000, 0.25 CPU | 368 / 695 | 3 / 6 | 283 / 590 | 64 / 178 | under 1 |
| 20,000, 0.25 CPU | 695 / 3,283 | 5 / 86 | 345 / 2,881 | 316 / 493 | under 1 |
| 10,000, 1 CPU | 455 / 1,606 | 4 / 5 | 401 / 1,564 | 51 / 55 | 1 / 1 |
| 20,000, 1 CPU | 594 / 2,849 | 3 / 4 | 502 / 2,760 | 87 / 89 | 1 / 1 |

**Cold** (12 single calls each, Postgres restarted and the VM's page cache dropped before each; with
12 samples the p95 is the maximum):

| library, Postgres | total | cache | embed | sql | rank |
| --- | --- | --- | --- | --- | --- |
| 10,000, 0.25 CPU | 859 / 1,564 | 14 / 94 | 270 / 1,066 | 545 / 630 | 1 / 1 |
| 20,000, 0.25 CPU | 917 / 2,665 | 10 / 86 | 303 / 1,800 | 679 / 985 | under 1 |
| 10,000, 1 CPU | 544 / 2,287 | 8 / 11 | 441 / 2,194 | 87 / 94 | under 1 |
| 20,000, 1 CPU | 412 / 3,277 | 8 / 10 | 280 / 3,154 | 122 / 133 | under 1 |

**Warm, four callers at once** (60 calls each). `SHED_EMBED_PERMITS=2` sends the callers past the
second to full text, with no embedding and no vector scan: "lexical" counts them.

| library, Postgres | total | cache | embed | sql | lexical |
| --- | --- | --- | --- | --- | --- |
| 10,000, 0.25 CPU | 900 / 2,011 | 82 / 168 | 298 / 1,339 | 494 / 910 | 26 of 60 |
| 20,000, 0.25 CPU | 2,894 / 3,504 | 96 / 191 | 317 / 714 | 2,300 / 2,901 | 9 of 60 |
| 10,000, 1 CPU | 13 / 281 | 2 / 6 | 0 / 244 | 10 / 26 | 54 of 60 |
| 20,000, 1 CPU | 17 / 311 | 2 / 5 | 0 / 257 | 14 / 50 | 55 of 60 |

The 1 CPU rows are mostly full-text answers, so their `sql` says nothing about the vector scan.

## The four suspects

### 1. The query embedding call: guilty

The provider's own time. 40 direct calls on new connections: TCP and TLS 33 ms (p50), answer 364 ms
at p50 and 5.7 s at p95; 40 on one kept connection: 578 ms and 6.6 s. So the handshake is not it
(the server reuses its connections anyway). It varies from one sample to the next: two later ones,
of 50 and 100 calls, had a p95 of 2.4 and 1.3 s.

Pinning OpenRouter's routing (`provider.sort=throughput`) looked better in the first sample (p95
1.8 s against 2.4 s, 50 calls) and was no better in the second (1,345 ms against 1,316 ms, 100
calls), so it is not proposed.

### 2. Neon scaling up from 0.25 CU: matters for large libraries and bursts

Not emulated: no autoscaling here, only the two ends. What the CPU buys, warm `sql` p50: 64 to
51 ms (10,000), 316 to 87 ms (20,000), and with four callers 2.3 s at 0.25 CPU on 20,000. Until
Neon has scaled up, a burst is served at the 0.25 column. A minimum of 0.5 CU was not measured.

### 3. Cold pages: half a second here, unknown on Neon

Cold minus warm `sql` p50 at 0.25 CPU: 480 ms (10,000), 360 ms (20,000); at 1 CPU 35 ms. The local
disk understates Neon, which reads from a storage service over the network. `EXPLAIN (ANALYZE,
BUFFERS)` of the vector half, cold, reads 9,413 pages (74 MB) for the 10,000 library and 17,472
(137 MB) for the 20,000 one; the second is more than `shared_buffers`, and a warm run of it still
reads 8,434 from outside them. At an **assumed** 0.1 to 0.5 ms a page on Neon that is 1 to 5 s and
2 to 9 s. The full-text half reads 108 to 200 pages (under 5 ms) for the probe's kind of question.

### 4. Ranking and SQL: rank cleared, SQL is the vector scan

`rank` is at most 2 ms. `cache` is under 15 ms at p50 for one caller (p95 up to 94 ms on 0.25 CPU;
p50 80 to 100 ms when four callers share 0.25 CPU, 2 ms on 1 CPU). `sql` is the exact scan. It was tried with the vectors stored in the row
(`SET STORAGE PLAIN`, on copies of the two libraries): buffer hits fall by 45 to 63 % and a
warm 10,000 scan went from 23 to 13 ms at 1 CPU; at 0.25 CPU `EXPLAIN`'s times moved by less than
they vary between identical tables, and the 20,000 one read more from disk, not less.

## The cold 6 s

No cold run here reached it. The likeliest sum, **not confirmed**: an embedding that runs into the
5 s timeout (`EMBEDDINGS_QUERY_TIMEOUT_SECONDS`), then a full-text answer from a cold database. 9 of
the 80 direct calls above were over 5 s. A production header with `embed` near 5,000 and
`x-context9-degraded: lexical` would confirm it; a large `sql` instead would point at cold pages.

Production's 1.43 s p95 sits inside what the warm tables give (0.7 to 3.3 s, moved by `embed`).

## Task 13's fixes

| fix | decision | why |
| --- | --- | --- |
| Query-embedding cache (24 h, shared) | **Not taken** | The tail is the call for a new question, which no cache answers. A repeat is already answered by the response cache (1 h) and the in-process vector cache (10 min). No number here says how often a question returns after that ([below](#deployers-measurement)). |
| `retrieval:warm` every 5 minutes | **Not taken**, judge again on production | Cold pages cost 0.5 s here. Twenty versions of django's size are 1.5 GB of vector pages, which a 1 GB compute cannot keep, so it would evict what it warms. Take it, bounded by size (about 5 versions), if the deployer's cold `sql` p95 is over 1.5 s. |
| Query shape | **Not taken** | Full text, the half a new query shape would bound, stays under 200 ms even in the any-word fallback ([FASTAPI-500.md](FASTAPI-500.md)). In-row vectors, tried for the vector half, need a rewrite of a 2.3 GB table for a gain the 0.25 CPU runs do not show. |

The one change these numbers do support is **not among Task 13's three**: a shorter
`EMBEDDINGS_QUERY_TIMEOUT_SECONDS`, 5 to 2. It is a variable, and it caps `embed` at 2 s. The cost
is answers ranked by full text alone: the server's own `embed` p95 was over 2 s in 2 of the 4 warm
and 2 of the 4 cold one-caller cells, so more than 5 % of answers would lose the vector ranking
there. Of the direct calls, 19 of 80 (24 %) took over 2 s in the bad window and under 5 % of 200 in
a later one (slowest 2.2 s). It is the owner's trade of quality for latency and needs a full-text
eval run beside it.

## The plan's target

Uncached p95 under 1 s and cold p95 under 3 s, at 0.25 CPU on the 10,000-snippet library. That cell
meets both here for one caller: 695 ms warm, 1,564 ms cold. The others do not all: warm p95 is 1.6 to
3.3 s in the other three one-caller cells, mostly through `embed`, and 2.0 s for four callers on the
target's own library and CPU (`sql` 910 ms, `embed` 1.3 s); cold, only 20,000 on 1 CPU is over 3 s
(3.3 s, `embed`). So these runs cannot settle the production target, which hangs on the embedding
times from production's region, Neon's cold reads and how many callers overlap: the deployer's
measurement. The owner's option of a 0.5 CU minimum (about $19 a month more, not measured) would
only help `sql`, not `embed`.

Also worth knowing: with four callers at once, 9 to 55 of 60 answers lost the vector ranking
(`SHED_EMBED_PERMITS=2`), so those latencies are flattered.

## Deployer's measurement

Not run here. After the M7 release, with a file naming served libraries only (asking for another
one requests its indexing), one near 10,000 snippets and the largest:

```sh
printf '/django/django\n' >libs.txt   # and the largest served library
scripts/latency-probe.sh https://context9.example.com libs.txt
printf '/django/django\n' >one.txt
CALLS=12 scripts/latency-probe.sh https://context9.example.com one.txt --cold   # about 3 hours
```

The probe only reads, though each answer counts as a query of its library. Paste the output here,
and judge again: `embed` against the timeout, cold `sql` against the warm-up, and `client` minus
`total` for the network and the app's own start.

The embedding cache turns on how often a question returns after the caches above have dropped it.
That rate cannot be read: `query_stats` holds a count per library and day, nothing of the queries.

_(deployer's output)_
