# Launching milestone 7 on the live server

**This list is performed by the owner/deployer only; the implementer runs none of it.** No agent runs any step of this file.

These are the production steps for milestone 7 on `https://context9.example.com`, in order. "Commands tab" is the environment's Commands tab on Laravel Cloud: it stops a command after 30 minutes and ends a session that prints nothing for 15. "Your machine" is a checkout of this repository. The `psql` lines work in the Commands tab or on your machine with `DATABASE_URL` set. [RUNBOOK.md](RUNBOOK.md) says what to do when something fails.

**Nothing is deleted before step 3.** No option named here is a default: leaving things as they are is always allowed.

## 1. Deploy

- **Who, where:** you. Merge the branch, then press Deploy on Cloud (a push may already have started it). The deploy command runs two migrations, the docs-site columns and an index on `snippets.document_id`. The index is built `CONCURRENTLY`: reads and writes go on while it builds, but it waits for transactions already open (an index run's) to end. Without it the prunes of steps 4 and 5 scan all of `snippets` once per deleted document.

```shell
context9-server migrate --force
```

- **Success:** the deploy log names `2027_01_02_100000_docs_site_switch` and `2027_01_03_100000_index_snippets_document_id` and ends `2 migrations ran.`; then

```shell
curl -s https://context9.example.com/ready
```

answers `"ready":true`, and `context9-server config:check` in the Commands tab lists nothing.
- **If not:** a failed migration cancels the rollout and the old version keeps serving. Read the deploy log. `ready: false` names the failing check ([RUNBOOK.md](RUNBOOK.md#health)). Do not go on.

## 2. Read production's numbers

- **Who, where:** you, Commands tab. Create `docs/m7/PROD-BEFORE.md` on your machine and paste the date and all output into it. Read the size in bytes, not through `pg_size_pretty`, which counts 2^20 and calls it MB.

```shell
psql "$DATABASE_URL" -c "SELECT pg_database_size(current_database()) AS bytes, (SELECT count(*) FROM snippets) AS snippets"
psql "$DATABASE_URL" -c "SELECT l.slug, count(*) AS snippets FROM snippets s JOIN library_versions v ON v.id = s.library_version_id JOIN libraries l ON l.id = v.library_id GROUP BY l.slug ORDER BY snippets DESC"
printenv LIBRARY_CAP SEED_RESERVE DOCS_SITE_MAX_PAGES EMBEDDINGS_QUERY_TIMEOUT_SECONDS SEED_MAX_DB_BYTES
```

- In the Cloud dashboard, open the environment's **General Settings → Runtime**, note whether a Node version is offered, and record it under "Deployer" in [NODE.md](../m7/NODE.md).
- **Success:** the file holds the totals and one line per library (at the seed pause: 339,954 snippets; ruff, fastapi and next.js the largest). `printenv` skips a variable that is not set, so check which lines are missing.
- **If not:** if `psql` is not found or cannot connect there, run the same lines from your machine with the database's URL from the dashboard.

## 3. Snapshot first

Point-in-time restore is the only backup. **Do this before any `--apply`.**

- **Who, where:** you. In the Commands tab, note the time:

```shell
psql "$DATABASE_URL" -c "SELECT now()"
```

Write it into `docs/m7/PROD-BEFORE.md`. In the Cloud dashboard, open the database and confirm that the restore window (7 days) reaches that time.
- **Success:** a UTC timestamp is written down and the dashboard offers a restore point at it.
- **If not:** do not prune. A restore creates a new cluster and leaves the old one untouched; [RESTORE-DRILL.md](RESTORE-DRILL.md#cloud-point-in-time-restore-the-primary) has the steps.

## 4. Prune old release notes

**Before:** step 1's deploy has finished, and the index of `2027_01_03_100000_index_snippets_document_id` is valid. The deploy log names a migration before it runs, so the name there is not the check. Without that index, do not run a prune.

```shell
psql "$DATABASE_URL" -c "SELECT indisvalid FROM pg_index WHERE indexrelid = to_regclass('snippets_document_id_index')"
```

- **Success:** one row, `t`.
- **If not** (`f` or no row): run `context9-server migrate --force` again, then the query. If it still is not `t`, do not prune.

- **Who, where:** you, Commands tab. First the dry run, which changes nothing:

```shell
context9-server library:prune-history
```

It prints `<library>: would remove N snippets (about X MB)`, under it the folders that would lose the most (`from docs/releases (300), packages/a (20)`), and ends `would remove N snippets (...); run with --apply to delete them`. By [COSTS.md](../COSTS.md#after-pruning)'s arithmetic expect about 50,000 (computed, not measured on production). Then the three with the most release notes, one at a time:

```shell
context9-server library:prune-history /typescript-eslint/typescript-eslint --apply
context9-server library:prune-history /pandas-dev/pandas --apply
context9-server library:prune-history /sqlalchemy/sqlalchemy --apply
```

then the rest:

```shell
context9-server library:prune-history --apply
```

- **Read the folder list before every `--apply`** (steps 4 and 5): under each library, `from <folder> (<snippets that would go>), ...` names the 10 folders losing the most, then `and N more folders`. A folder is shown as far as its first language directory (`docs/ja`), else as the page's own; `the root` is the repository's top level. Check that each name is what you mean to lose: release notes here, another language in step 5.

- **Success:** the last line reads `freed N snippets (...)` with nothing about skipped versions.
- **If the last line ends `skipped N versions (busy, staged or indexed again), run again for them`:** wait until `/admin/status` shows no run queued or indexing, and run the same command again until it no longer does.
- **If it errors:** stop. Each batch is its own transaction, so what was printed as removed is gone and the rest is untouched; running it again is safe. If the dry run or a result looks wrong (a library losing most of its snippets), do not go on. **What `--apply` removed comes back only by a point-in-time restore** to step 3's time: `library:reindex` applies the same rules and leaves the same pages out.
- **Time:** on 337,000 snippets and 0.25 CPU locally, 5 s for the history dry run, 18 s for its `--apply` and 8 s for the translations `--apply` ([PRUNE-MEASURED.md](../m7/PRUNE-MEASURED.md#time-at-productions-size-on-025-cpu)). Not measured on Cloud, where a cold cache reads from Neon's storage: expect longer.
- **If the Commands tab stops it at 30 minutes:** that is safe; run the same command again until it ends with `freed`.

## 5. Prune translated pages

- **Who, where:** you, Commands tab. The dry run, then fastapi, then the rest:

```shell
context9-server library:prune-translations
context9-server library:prune-translations /fastapi/fastapi --apply
context9-server library:prune-translations --apply
```

- **Read first:** the dry run's `from ...` lines, as in step 4. An English folder among them (`docs/de` that is not German) stays only if a `folders` entry in that repository's `context9.json` itself names it (`docs/de`; a parent such as `docs` does not count). `folders` also limits what is indexed to what it lists, and the prune reads the entry from the last index run, so the library needs a `library:reindex` before the dry run shows it.
- **No undo but the restore:** as in step 4, `library:reindex` leaves the same pages out.
- **If the Commands tab stops it at 30 minutes:** run the same command again until it ends with `freed`.
- **Success:** as in step 4 (the same last line, and the same rerun when it reports skipped versions). A sample of fastapi lost 17,846 snippets ([PRUNE-MEASURED.md](../m7/PRUNE-MEASURED.md)). Lines `kept translated paths: ...` are expected: those libraries have no English docs, or no root README to tell by.
- Then check fastapi (the added word avoids an answer cached before the prune):

```shell
curl -s -i "https://context9.example.com/api/v2/context?libraryId=/fastapi/fastapi&query=Depends+dependencies&language=Python"
```

The answer is `200`, in English, with code, and no source under `docs/ja/`, `docs/de/` or another language folder.
- **Left over:** this command goes by path. Non-English pages that only the content rule catches need a `library:reindex` of that library.
- **If not:** as in step 4. A `503 timeout` right after a large delete: wait some minutes and ask again.

## 6. Size

- **Who, where:** you, Commands tab.

```shell
psql "$DATABASE_URL" -c "SELECT pg_database_size(current_database()) AS bytes, (SELECT count(*) FROM snippets) AS snippets"
```

- **Success:** the snippet count fell by the two totals of steps 4 and 5. **The bytes will not have fallen:** a delete gives the disk nothing back, and later runs reuse the room.
- Choose one (neither is a default):

| Choice | Money | Gives | Costs |
| --- | --- | --- | --- |
| Leave it | nothing | the next seeds fill the freed room | `SEED_MAX_DB_BYTES` (step 9) counts the files, free room included, so keep that in mind if it stops early |
| `VACUUM (FULL) snippets` | saves about $0.40 a month of storage and history (computed, 0.5 GB × $0.75); rewriting about 2 GB also adds about that much to the restore history for its 7 days (about $0.05 to $0.16 once, at the assumed rate) | about 2.50 GB to 2.00 GB (computed) | the indexes are rebuilt on the database's own CPU; an `ACCESS EXCLUSIVE` lock: every query on `snippets` waits until it ends, and the web server cancels one after 8 s (`503`). It needs free disk for the new copy. 0.5 to 2.4 s for 112 MB locally; in proportion 10 to 45 s for 2 GB, **not measured on Cloud** |

For the second, at a quiet time, with no run queued or indexing:

```shell
psql "$DATABASE_URL" -c "VACUUM (FULL) snippets"
```

- **Success:** it prints `VACUUM`, and the size query above is smaller. Record it in `PROD-BEFORE.md`.
- **If not:** an error (no disk, a lock not granted, a dropped connection) leaves the table as it was. Leave it.

## 7. Re-index what failed or came out thin

- **Who, where:** you, Commands tab, both queue workers up and `GITHUB_TOKEN` set. Check the IDs first (the seed list names `react/react`):

```shell
context9-server library:seed --report
```

Then queue them (no `--sync`: a large one outlasts the command):

```shell
context9-server library:reindex /react/react
context9-server library:reindex /webpack/webpack
context9-server library:reindex /aws/aws-sdk-js-v3
context9-server library:reindex /ruby/rake
context9-server library:reindex /spring-projects/spring-boot
```

- **Success:** each prints `Indexing is queued; ...`, `/admin/status` shows them finished with none failed, and `--report` shows them `served`. Local runs gave about: react 2,290 snippets, webpack 2,138, aws-sdk-js-v3 13,255, rake 148, spring-boot 1,942.
- **If a reindex says the library is not found:** it was never added; the next command and step 9 add it.
- When the queues are idle, queue the other failed first runs again:

```shell
context9-server library:seed --retry-failed --max-minutes 25 --max-db-bytes 3865470566
```

**This also resumes seeding:** it adds waiting entries as step 9 does, and no option retries without that (`--limit 0` stops before the retries further down the list). To measure latency and decide the options before anything new is added, leave this command out here and add `--retry-failed` to step 9's batches instead. A stop that leaves retries counts them (`N failed runs still to retry, run it again with --retry-failed`): run it again **with `--retry-failed`** until it no longer says so.
- **If a run fails again:** `--report` gives its reason. Each rerun with `--retry-failed` queues every still-failed run once more; a library that cannot index can go with `context9-server library:remove <library>`.

## 8. Measure latency and decide the options

- **Who, where:** you, your machine, after the queues are idle. List served libraries only (asking for another one requests its indexing); the probe only reads, though each answer counts as a query.

```shell
printf '/django/django\n/astral-sh/ruff\n' >libs.txt
scripts/latency-probe.sh https://context9.example.com libs.txt
printf '/django/django\n' >one.txt
CALLS=12 scripts/latency-probe.sh https://context9.example.com one.txt --cold   # about 3 hours
```

- **Success:** tables of `total`, `cache`, `embed`, `sql`, `rank` and `client` with `statuses: 200 x N`. Paste them under [LATENCY.md](../m7/LATENCY.md#deployers-measurement). The plan's targets: uncached p95 under 1 s, cold p95 under 3 s; neither is shown to be reached yet.
- **If not:** `is not served` means take that library out of the file. Read `degraded:` beside the numbers: those answers skipped the vector ranking and look faster.
- **Owner options.** Decided on 2026-12-28: no minimum-CU raise, `EMBEDDINGS_QUERY_TIMEOUT_SECONDS` stays 5, and an uncached p95 over 1 s is accepted for now. The first two rows below are kept for a later review.

| Option | When | Money | Trade-off |
| --- | --- | --- | --- |
| Postgres minimum 0.25 to **0.5 CU** (the database's settings in the dashboard) | `sql` is the large phase | about **$19 a month more** (730 h × 0.25 CU × $0.106), about $67 in all: **over the $60 spending limit**, so raise the limit first | helps `sql` only, not `embed`; not measured |
| `EMBEDDINGS_QUERY_TIMEOUT_SECONDS` **5 to 2** (the Variables, then redeploy) | `embed` is the large phase | nothing | caps `embed` at 2 s, and more answers are ranked by full text alone (in the rehearsal, 24 % of direct calls took over 2 s in a bad window, under 5 % later, [LATENCY.md](../m7/LATENCY.md#task-13s-fixes)). Run a full-text eval beside it. Set 5 to undo |
| `VACUUM (FULL) snippets` | step 6 | saves about $0.40 a month | the lock in step 6 |

## 9. Resume seeding

- **Who, where:** you. In the environment's Variables set this (90 % of 1 CU's 4 GiB) and redeploy:

```shell
SEED_MAX_DB_BYTES=3865470566
```

Then in the Commands tab, both workers up and `GITHUB_TOKEN` set, one batch at a time, never two at once:

```shell
context9-server library:seed --limit 40 --max-minutes 25
```

- **The size stop can be passed.** It is checked before each add, so runs already queued or indexing finish and grow the database afterwards: up to `SEED_MAX_INFLIGHT` (2) libraries of at most `INGEST_MAX_LIBRARY_SNIPPETS` (100,000) snippets each, at 7,350 bytes about 1.47 GB, so at worst about 5.34 GB, past 1 CU's 4.29 GB. Other versions of those libraries, step 7's reindexes, refreshes and lookups are not waited for either. The largest library seen (ruff, 46,586) is 0.34 GB, inside the 0.43 GB the limit leaves. Where 4 GiB must not be passed, add `--max-inflight 1` and set `SEED_MAX_DB_BYTES=3559967296` (4 GiB less one library at the cap).
- **A batch ends in one of these ways:** `N added, 0 failed, 0 deferred.` alone (the 40 were added: run again); `stopped at the time limit: N added, M waiting; run it again to go on` (run again); `stopped at the size limit: H of L bytes` or `stopped at the cap: N added, M waiting` (**done**). The cap stop is at 260 libraries held (`LIBRARY_CAP` 300 less `SEED_RESERVE` 40, owner packages counted), but the size is what should stop it first if the corpus grows more than expected. Stop too if a batch adds nothing and prints no `stopped` line.
- **After each batch**, when the queues are idle, read the size, the latency and the OpenRouter balance (its dashboard):

```shell
psql "$DATABASE_URL" -c "SELECT pg_database_size(current_database()) AS bytes, (SELECT count(*) FROM snippets) AS snippets"
printf '/django/django\n' >one.txt
scripts/latency-probe.sh https://context9.example.com one.txt   # your machine
```

- **If not:** stop seeding when OpenRouter sends its low balance email, when p95 passes 1.43 s and `sql` is what grew ([COSTS.md](../COSTS.md#if-the-database-outgrows-memory)), or when runs keep failing. Stopping is safe; running it again goes on. A batch that retries failed runs needs `--retry-failed` on every rerun.

## 10. Docs sites, one library at a time

- **Who, where:** you. **Only after checking the site's content licence.** For each library that `--report` lists as thin and whose site you checked:

```shell
psql "$DATABASE_URL" -c "SELECT slug, origin, docs_url FROM libraries WHERE slug = '/owner/name'"
context9-server library:docs-site /owner/name --enable --licence "<what you checked, where, when>"
context9-server library:reindex /owner/name
```

- It needs a `docs_url` on the library and the library to be the operator's (`library:adopt /owner/name` takes over an on-demand one). Without a `docs_url`, the only way is `library:remove /owner/name`, then `library:add owner/name --docs-url https://...`. **Warning: `library:remove` also deletes the library's feedback, query statistics and flags**, and only a point-in-time restore brings them back.
- The site is crawled only while the repository's own docs are thin. Where step 2 showed `DOCS_SITE_MAX_PAGES` above 0 (or unset: the default is 120), the operator's thin libraries are crawled already, switched on or not.
- **Success:** `Docs site <url> on for <library>; ...`, and after the run `context9-server library:list` shows the licence note beside it.
- **If not:** `context9-server library:docs-site /owner/name --disable`, then `library:reindex /owner/name`.

## 11. Correct COSTS.md

- **Who, where:** you, your machine. Read the size and counts once more (step 9's query and step 2's per-library query), then correct [COSTS.md](../COSTS.md#the-seeded-launch-corpus): bytes a snippet, snippets a library, what the prunes removed, and both options' shares.

```shell
cargo test --test seed_list
```

- **Success:** the tables hold production's figures, and `costs_md_shows_the_seed_arithmetic` passes.
- **If not:** the test names the figure whose arithmetic no longer adds up; update the text and the test together.
