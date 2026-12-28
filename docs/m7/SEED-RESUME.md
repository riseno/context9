# Seeding in batches

The first production seed was cut twice by the Commands tab's 30 minute limit. `library:seed` now ends by itself: it stops adding after `SEED_MAX_MINUTES` (25, `--max-minutes`, 0 for none), waits at most 3 minutes more for the runs in flight, and with `SEED_MAX_DB_BYTES` (`--max-db-bytes`, 0 by default) adds nothing to a database of that size. While it waits it prints a line every minute.

## Resuming the production seed (deployer)

Follow [LAUNCH-M7.md](../ops/LAUNCH-M7.md#9-resume-seeding), step 9: it sets the size stop and the batch size, and says what each ending means.

## Rehearsal

2026-12-27, on a scratch database in the test Postgres (dropped afterwards), one `queue:work --queue=indexing,default --concurrency=2`, local Ollama (nomic-embed-text), real GitHub repositories, `LIBRARY_CAP=30 SEED_RESERVE=5`. Never production.

| Command | Took | Ended with |
| --- | --- | --- |
| `library:seed --sample 10 --max-minutes 1` | 108 s | `stopped at the time limit: 5 added, 5 waiting; run it again to go on` |
| the same again | 108 s | `stopped at the time limit: 4 added, 1 waiting; run it again to go on` |
| the same again | 1 s | `1 added, 0 failed, 0 deferred.` |
| `library:seed --sample 20 --max-db-bytes 1000000` | 0 s | `stopped at the size limit: 51328691 of 1000000 bytes`, `0 added` |

Each rerun skipped what was there and went on at the next entry: 10 libraries, one version each. Both time stops waited past the minute only until nothing was in flight, inside the 4 minute bound.
