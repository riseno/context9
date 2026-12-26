# Seed rehearsal

## `seed:check` on the committed list (2026-12-26)

Run it before seeding production. It only reads the host's API; it writes nothing to the database.

```
$ GITHUB_TOKEN=$(gh auth token) laravel seed:check
300 entries, 0 stale.
```

Exit 0, 5 min 24 s. No entry needed fixing, so `seed/libraries.json` is unchanged.

The failing path, checked against GitHub with a one-entry list (`--file`) naming a renamed repository:

```
┌───────────────┬────────────────────────┐
│ Repository    ┆ Change                 │
╞═══════════════╪════════════════════════╡
│ facebook/jest ┆ renamed to jestjs/jest │
└───────────────┴────────────────────────┘
1 entries, 1 stale.
```

Exit 1.

## The 30-library rehearsal (2026-12-26)

`scripts/seed-rehearsal.sh`, with `GITHUB_TOKEN=$(gh auth token)`, `LIBRARY_CAP=30 SEED_RESERVE=5 SEED_MAX_INFLIGHT=2` and one `indexing` worker (`--concurrency=2`, as production runs it). `scripts/seed-rehearsal.sh down` removes what it made. Nothing was seeded anywhere but the scratch database.

**Where it ran, unlike the plan:** Postgres was a container (`context9-m6-seed-pg`, 127.0.0.1:55494, data on tmpfs), but Ollama ran natively (127.0.0.1:55495, `nomic-embed-text` at 768), not in a container: the Docker engine here has 2 CPUs, too slow to embed. Native Ollama uses the GPU (Metal, Apple M5 Pro), so **no rate below is a CPU rate**.

### The sample

`--sample 30` takes each registry's share of the 300, spread evenly through that registry's entries: npm 9 (of 90), PyPI 6 (60), crates.io 5 (45), Packagist 3 (30), Maven 3 (30), Go 2 (25), RubyGems 2 (20). It is a sample of names by ecosystem and rank, not of sizes: 25 libraries do not pin down a long-tailed mean (see the first run, below).

It did not do that before this rehearsal: it took every tenth entry, which keeps step with the list's interleaving and drew npm 20, crates.io 5, Go 5 and nothing else. Fixed, with a test (`sample_takes_each_registrys_share`), and the rehearsal run again. The numbers here are the second run's unless they say "first run".

### 1. Dry run

```
$ library:seed --dry-run --sample 30
/microsoft/typescript: would add
/boto/boto3: would add
/serde-rs/serde: would add
/sebastianbergmann/phpunit: would add
/qos-ch/slf4j: would add
/stretchr/testify: would add
/ruby/rake: would add
/chaijs/chai: would add
/pallets/click: would add
/gresau/schemars: would add
/sass/dart-sass: would add
/radix-ui/primitives: would add
/open-telemetry/opentelemetry-python: would add
/seldaek/monolog: would add
/pgjdbc/pgjdbc: would add
/rust-ndarray/ndarray: would add
/cheeriojs/cheerio: would add
/onsi/ginkgo: would add
/python-websockets/websockets: would add
/thoughtbot/factory_bot: would add
/sveltejs/svelte: would add
/petgraph/petgraph: would add
/redis/node-redis: would add
/langchain-ai/langchain: would add
/codeception/codeception: would add
stopped at the cap: 25 added, 5 waiting
25 would be added, 0 failed, 0 deferred.
```

### 2. Seeding, with the worker killed half-way

```
$ library:seed --sample 30
/microsoft/typescript: added
/boto/boto3: added
waiting for 2 runs
/serde-rs/serde: added
/sebastianbergmann/phpunit: added
waiting for 2 runs
/qos-ch/slf4j: added
waiting for 2 runs
/stretchr/testify: added
waiting for 2 runs
/ruby/rake: added
waiting for 2 runs
/chaijs/chai: added
waiting for 2 runs
/pallets/click: added
waiting for 2 runs
/gresau/schemars: added
waiting for 2 runs
/sass/dart-sass: added
waiting for 2 runs
/radix-ui/primitives: added
waiting for 2 runs
/open-telemetry/opentelemetry-python: added
waiting for 2 runs
/seldaek/monolog: added
waiting for 2 runs
/pgjdbc/pgjdbc: added
waiting for 2 runs
/rust-ndarray/ndarray: added
waiting for 2 runs
/cheeriojs/cheerio: added
waiting for 2 runs
/onsi/ginkgo: added
waiting for 2 runs
/python-websockets/websockets: added
/thoughtbot/factory_bot: added
waiting for 2 runs
/sveltejs/svelte: added
/petgraph/petgraph: added
waiting for 2 runs
/redis/node-redis: added
waiting for 2 runs
/langchain-ai/langchain: added
waiting for 2 runs
/codeception/codeception: added
stopped at the cap: 25 added, 5 waiting
25 added, 0 failed, 0 deferred.
```

The cap stop is the line before the last: 30 (`LIBRARY_CAP`) less 5 (`SEED_RESERVE`) is 25, and 5 entries wait.

```
15:34:17 kill -9 of the worker, 12 served
-- jobs (id | queue | attempts | reserved)
12 | indexing | 1 | t
14 | indexing | 1 | t
-- unfinished (library | state | embedded | left)
/radix-ui/primitives | indexing | 0 | 1
/seldaek/monolog | indexing | 32 | 192
15:34:22 worker started, pid 80830
15:34:22 workflow:recover
No overdue workflow runs found.
15:40:35 queue drained
-- index runs of the versions that were unfinished at the kill, and failed jobs
0
```

`kill -9` with 12 served and two jobs reserved. `/seldaek/monolog` had 32 snippets embedded and 192 to go; `/radix-ui/primitives` was still fetching and had staged nothing (the script then printed a 1 in its `left` column for no snippets; fixed since). The new worker took the dead one's job when its reservation lapsed, 49 s after the kill; `workflow:recover` had nothing to do, as no wake-up was lost. monolog's second embed attempt recorded `{"reused":16,"embedded":176}`: 192, the ones left, so the 32 done were not embedded again. No failed job, and every library drained. The first run showed the same: `/rust-bakery/nom` killed at 128 of 389, resumed with `"embedded":261`.

### 3. The second run changes nothing

```
$ library:seed --sample 30
/microsoft/typescript: skipped (exists)
/boto/boto3: skipped (exists)
/serde-rs/serde: skipped (exists)
/sebastianbergmann/phpunit: skipped (exists)
/qos-ch/slf4j: skipped (exists)
/stretchr/testify: skipped (exists)
/ruby/rake: skipped (exists)
/chaijs/chai: skipped (exists)
/pallets/click: skipped (exists)
/gresau/schemars: skipped (exists)
/sass/dart-sass: skipped (exists)
/radix-ui/primitives: skipped (exists)
/open-telemetry/opentelemetry-python: skipped (exists)
/seldaek/monolog: skipped (exists)
/pgjdbc/pgjdbc: skipped (exists)
/rust-ndarray/ndarray: skipped (exists)
/cheeriojs/cheerio: skipped (exists)
/onsi/ginkgo: skipped (exists)
/python-websockets/websockets: skipped (exists)
/thoughtbot/factory_bot: skipped (exists)
/sveltejs/svelte: skipped (exists)
/petgraph/petgraph: skipped (exists)
/redis/node-redis: skipped (exists)
/langchain-ai/langchain: skipped (exists)
/codeception/codeception: skipped (exists)
stopped at the cap: 0 added, 5 waiting
0 added, 0 failed, 0 deferred.
```

The script compared, before and 30 s after, every version's state, generation, commit, snippet count and `indexed_at`, and the counts of workflow runs (25), index runs (25) and snippet rows (38,570):

```
second run: no library, version, run or snippet row changed
```

### 4. Report

```
$ library:seed --report --sample 30
/microsoft/typescript: served, 304 snippets
/boto/boto3: served, 717 snippets
/serde-rs/serde: served, 166 snippets
/sebastianbergmann/phpunit: served, 1150 snippets
/qos-ch/slf4j: served, 464 snippets
/stretchr/testify: served, 810 snippets
/ruby/rake: served, 496 snippets, fallback
/chaijs/chai: served, 2657 snippets
/pallets/click: served, 663 snippets
/gresau/schemars: served, 221 snippets
/sass/dart-sass: served, 660 snippets
/radix-ui/primitives: served, 2833 snippets
/open-telemetry/opentelemetry-python: served, 537 snippets
/seldaek/monolog: served, 224 snippets
/pgjdbc/pgjdbc: served, 860 snippets
/rust-ndarray/ndarray: served, 4186 snippets
/cheeriojs/cheerio: served, 234 snippets
/onsi/ginkgo: served, 990 snippets
/python-websockets/websockets: served, 700 snippets
/thoughtbot/factory_bot: served, 576 snippets
/sveltejs/svelte: served, 3091 snippets
/petgraph/petgraph: served, 8754 snippets
/redis/node-redis: served, 719 snippets
/langchain-ai/langchain: served, 236 snippets
/codeception/codeception: served, 6322 snippets
/spring-projects/spring-security: waiting
/naturalintelligence/fast-xml-parser: waiting
/laravel/rust-framework: waiting
/mongodb/mongo-python-driver: waiting
/solana-foundation/solana-web3.js: waiting
25 served, 0 indexing, 0 queued, 0 failed, 5 waiting, 0 withdrawn.
A waiting entry is not a library yet: why an entry was not added is not stored; --dry-run says.
Thin:
  /ruby/rake (496 snippets, fallback)
```

### Numbers

| Library | Snippets | Tokens | Documents | Source MB | Snippets from history files |
| --- | --- | --- | --- | --- | --- |
| /petgraph/petgraph | 8,754 | 1,167,095 | 103 | 14.48 | 75 |
| /codeception/codeception | 6,322 | 569,235 | 132 | 7.92 | 797 |
| /rust-ndarray/ndarray | 4,186 | 317,700 | 104 | 5.22 | 79 |
| /sveltejs/svelte | 3,091 | 271,046 | 170 | 1.08 | 1,087 |
| /radix-ui/primitives | 2,833 | 244,165 | 236 | 15.25 | 1,434 |
| /chaijs/chai | 2,657 | 191,696 | 123 | 3.36 | 177 |
| /sebastianbergmann/phpunit | 1,150 | 234,601 | 102 | 3.78 | 6 |
| /onsi/ginkgo | 990 | 177,233 | 24 | 0.67 | 219 |
| /pgjdbc/pgjdbc | 860 | 175,964 | 113 | 0.77 | 516 |
| /stretchr/testify | 810 | 84,367 | 15 | 1.64 | 0 |
| /redis/node-redis | 719 | 94,882 | 49 | 0.37 | 92 |
| /boto/boto3 | 717 | 90,468 | 85 | 0.39 | 0 |
| /python-websockets/websockets | 700 | 78,064 | 75 | 0.39 | 129 |
| /pallets/click | 663 | 84,038 | 41 | 0.32 | 61 |
| /sass/dart-sass | 660 | 61,837 | 33 | 0.29 | 525 |
| /thoughtbot/factory_bot | 576 | 49,034 | 102 | 0.18 | 0 |
| /open-telemetry/opentelemetry-python | 537 | 80,440 | 108 | 0.35 | 129 |
| /ruby/rake | 496 | 48,222 | 40 | 1.26 | 183 |
| /qos-ch/slf4j | 464 | 308,853 | 81 | 3.78 | 0 |
| /microsoft/typescript | 304 | 43,922 | 61 | 0.22 | 83 |
| /langchain-ai/langchain | 236 | 22,754 | 30 | 0.09 | 0 |
| /cheeriojs/cheerio | 234 | 22,395 | 18 | 0.09 | 0 |
| /seldaek/monolog | 224 | 41,065 | 16 | 0.21 | 86 |
| /gresau/schemars | 221 | 27,835 | 41 | 0.12 | 114 |
| /serde-rs/serde | 166 | 40,993 | 42 | 1.01 | 0 |

| | Second run (the sample) | First run (skewed sample) |
| --- | --- | --- |
| Added, served, failed | 25, 25, 0 | 25, 23, 2 |
| Snippets | 38,570 | 145,506 |
| Snippets a library: mean, median | **1,543**, 700 | 6,326, 1,573 (without `aws-sdk-go-v2`'s 88,456: 2,593, 1,449) |
| Source documents a library | 2.53 MB | 4.13 MB |
| `snippets` table and indexes | 231.8 MB, 6.0 KB a snippet, 9.3 MB a library | 818.9 MB, 5.6 KB a snippet |
| Tokens (`token_count`) | 4,527,904, 117 a snippet | 10,201,661, 70 a snippet |
| Embedded, reused | 28,595, 9,943 (26 % reused) [1] | 96,563, 48,815 |
| Embed throughput, while an embed step ran | 28,627 in 268 s: **107 a second** (GPU) | 96,691 in 1,528 s: 63 a second |
| First run queued to last finished | 618 s: 62 snippets a second [2] | 1,930 s: 75 a second |
| Fetch and parse, mean a library | 21 s | 31 s |

[1] The two sum to 38,538, 32 short of the 38,570 snippets: `monolog`'s first embed attempt saved 32 before the kill and, being killed, recorded no counts.

[2] Includes the kill: the 5 s before the new worker started and the wait for the dead worker's reservation to lapse (49 s from the kill in all). The first run's 1,930 s includes its kill the same way.

Bytes a snippet are at 768 dimensions; `docs/COSTS.md`'s 11,185 is at 1,024.

### Extrapolated to 300 libraries

**Everything in this section is extrapolated** from 25 libraries, assuming the other 275 look like them and none fail.

| | Arithmetic | Result (extrapolated) |
| --- | --- | --- |
| Snippets | 300 × 1,543 | 462,900 |
| Embedding, hosted | 462,900 ÷ 23.5 a second = 19,698 s | **5.5 h** (4.1 h if 26 % are reused again) |
| Embedding, at the sample's GPU rate | 462,900 ÷ 107 = 4,326 s | 1.2 h |
| Whole seeding, at the sample's pace (GPU) | 618 s × 300 ÷ 25 = 7,416 s | 2.1 h |
| Embedding on a CPU (`COSTS.md`'s 1.41 a second; none was measured here) | 462,900 ÷ 1.41 = 328,000 s | 3.8 days |
| OpenRouter, sample's tokens | 4,527,904 × 12 = 54.3M tokens × $0.01 per million | **$0.54** |
| OpenRouter, `COSTS.md`'s 130 tokens a snippet | 462,900 × 130 = 60.2M × $0.01 per million | $0.60 |
| Disk at 1,024 dimensions | 462,900 × 11,185 B | **5.2 GB** |

The mean decides all of it, and one monorepo can move it: with the first run's 6,326 the same lines give 1.9M snippets, 22 h hosted, $1.33 (at 70 tokens) and 21 GB. The 44 distinct libraries of both runs together average 4,073: 1.2M snippets, 14 h, 14 GB.

### The hosted-mean assumption does not hold

`docs/COSTS.md` assumes **1,058** snippets a library. The sample's mean is **1,543, 46 % higher** (more than the 25 % allowed), so Task 21 should use 1,543. It matters for the cap: by `COSTS.md`'s memory bound (4 GB ÷ 11,185 B = 384,000 snippets on 1 CU), the database holds 384,000 ÷ 1,543 = **about 250 libraries, not 360**, and 300 libraries' 462,900 snippets are past it. `LIBRARY_CAP=300` wants a fresh look (about 200 keeps the same margin), or history files left out (below).

### Quality: failure classes

| Class | Seen in | Fix |
| --- | --- | --- |
| Over `INGEST_MAX_TOTAL_BYTES` (50 MB of documentation) | first run: `aws/aws-sdk-js-v3` | A `context9.json` with `excludeFolders`, which the owner lacks, or a higher cap. Not the list's fault. |
| Over `INGEST_MAX_CLONE_BYTES` (200 MB checkout) | first run: `mongodb/node-mongodb-native` (27,898 files of generated API pages under `docs/`) | A higher cap. `context9.json` cannot help: its filters apply after the checkout. This one is also tried three times, though it cannot succeed. |
| Docs site lost: `docsUrl` redirects out of its own directory | `langchain-ai/langchain`: 236 snippets, mostly `AGENTS.md` and package READMEs | **List fix, done** (`overrides.json`). Re-indexed here afterwards: 1,575 snippets, 60 site pages. Asking each of the 300 `docsUrl`s where it redirects found the same, fixed too, for `testing-library/react-testing-library`, `laravel/pint`, `huggingface/transformers` and `aws/aws-sdk-php`. `react-testing-library`'s own directory redirects to a 404, so its `docsUrl` is `/docs/`, the whole Testing Library docs: a crawl of it here indexed 114 pages, its 7 among them. `pint`, `transformers` and `aws-sdk-php` were checked by their redirects only, not crawled. |
| Release history outweighs the docs | `aws-sdk-go-v2` 98 % of 88,456 (first run), `dart-sass` 80 %, `pgjdbc` 60 %, `radix-ui/primitives` 51 % | `context9.json` `excludeFiles`, which the owners lack. Retrieval already ranks history down; it still costs disk, memory and embedding. Leaving per-package changelogs out at ingest is a design change, not made. |
| The wrong documentation | `microsoft/typescript`: 304 snippets of contributor notes; the repository's docs are enough files that its site is not crawled | None in the list: `microsoft/TypeScript-website` is CC-BY-4.0, which is not indexed. |
| Fallback (no documentation folder) | `ruby/rake`: 496 snippets, marked `fallback` | None needed; its site was crawled. |
| The cap | 5 entries `waiting` | As designed. |

No library was thin by the report's measure (under 10 snippets). A failed library still counts against `LIBRARY_CAP` (the first run's 25 added held 23 served), so on production `library:seed --report` should be read and the failed ones removed or fixed.
