# Launching milestone 6 on the live server

**Performed by the owner only. Not done by the implementer.** No agent runs any step of this file.

These are the production steps for milestone 6 on `https://context9.example.com`, in order. "Commands tab" is the environment's Commands tab on Laravel Cloud. [GO-LIVE.md](GO-LIVE.md) has the settings from the first launch, [RUNBOOK.md](RUNBOOK.md) what to do when something fails, [COSTS.md](../COSTS.md#the-seeded-launch-corpus) the money.

**Read before seeding (step 8):**

- **No off-platform backup on Starter at this size.** The dump is 1.39 GB at 200 seeds and 1.81 GB at 260; Flex 2 GiB has disk for about 0.3 GB. `backup:run` will fail and raise `backup_failed`. Choose first: [COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit).
- **The cap is decided: seed 260, `LIBRARY_CAP=300`.** 260 libraries at the sample's mean do not fit in the memory of 1 CU (104 %), so reads may get slower.
- **Raise the Cloud spending limit ($60) before choosing any option in COSTS.md that costs more.**

## 1. Merge and push

- **Who, where:** you, on your machine. This is your go: it is the first time milestone 6 leaves it.

```shell
git checkout main
git merge --no-ff m6-launch
git push origin main
```

- **Check:** GitHub shows the merge on `main`, and the `ci` workflow passes on it, its `audit` job and container build included. Neither has run on GitHub before.

## 2. The build runs Node 22

- **Who, where:** you, on the Cloud deployment's build log. The build command is `node -v && npm ci --audit false` ([LARAVEL-CLOUD.md](LARAVEL-CLOUD.md#commands)); set it if it lacks `node -v &&`.
- **Check:** the log's first line reads `v22.x`. If it does not, set Node 22 in the environment's settings and deploy again.

## 3. Deploy

- **Who, where:** you, press Deploy (a push may already have started it). The deploy command is `context9-server migrate --force`.
- **Check:** it prints `1 migration ran.`; then `/up` answers 200 and `/ready` says `ready: true`. In the Commands tab, `context9-server config:check` lists nothing.
- **Rolling back past this release:** read "Roll back" in [RUNBOOK.md](RUNBOOK.md#operating-on-laravel-cloud) first (versioned doc folders).

## 4. django

The django on the server was added on demand and stopped at the on-demand file cap.

- **Who, where:** you, Commands tab. If the tab times out, leave out `--sync` and let the worker do it.

```shell
context9-server library:adopt /django/django --sync
```

- If it refuses because django is **disallowed** (withdrawn when a cap stopped its first run), remove it and add it again:

```shell
context9-server library:remove /django/django
context9-server library:add django/django
```

- **Check:** `/admin/status` shows the run finished, and `https://context9.example.com/api/v2/context?libraryId=/django/django&query=how+do+I+filter+a+queryset` answers with snippets.

## 5. Re-index what is already live

Section titles and the merged text answer apply to a library when it is indexed again.

- **Who, where:** you, Commands tab: once for each library on `/libraries` (django is done by step 4).

```shell
context9-server library:reindex /pinojs/pino
```

- **Check:** `library:reindex` queues the run; `/admin/status` shows no failed run, and an answer from that library shows one block per section.

## 6. Check the seed list

- **Who, where:** you, Commands tab or your machine with `GITHUB_TOKEN` set. It only reads GitHub, and takes about 6 minutes.

```shell
context9-server seed:check
```

- **Check:** `300 entries, 0 stale.` For a stale entry, fix `seed/libraries.json` by a commit and deploy (the list is built into the server).

## 7. The cap

- **Who, where:** you, the environment's Variables. Decided: `LIBRARY_CAP=300`, `SEED_RESERVE` unset (40), so seeding stops at 260 and 40 places stay for on-demand lookups and approvals. Redeploy if you changed anything.
- **Check:** `/funding` shows a cap of 300.

## 8. Seed

- **Who, where:** you, Commands tab. Both queue workers up, `GITHUB_TOKEN` set. Read [RUNBOOK.md](RUNBOOK.md#seeding) first.

```shell
context9-server library:seed --dry-run
```

- Read what it says. Then the first 200 only:

```shell
context9-server library:seed --limit 200
```

- After the first hour look at `/admin/status` and OpenRouter's usage. **The OpenRouter low balance email is the stop signal**: stop the command and find the cause. Stopping is safe; running it again goes on.
- When `library:seed --report` shows none queued or indexing, read the database's size:

```shell
psql "$DATABASE_URL" -c "SELECT pg_size_pretty(pg_database_size(current_database())), (SELECT count(*) FROM snippets) AS snippets"
```

- 1 CU keeps 4 GB in memory. Read [COSTS.md](../COSTS.md#if-the-database-outgrows-memory), then seed the rest:

```shell
context9-server library:seed
```

- **Check:** it ends with `stopped at the cap: N added, M waiting`.

## 9. Review the result

- **Who, where:** you, Commands tab.

```shell
context9-server library:seed --report
```

- **Check:** read the failed runs and the thin libraries at the end. Queue failed first runs again with `library:seed --retry-failed`; remove what is not worth a place with `library:remove`.

## 10. pgvector's version

- **Who, where:** you, against Cloud's database.

```shell
psql "$DATABASE_URL" -c "SELECT extversion FROM pg_extension WHERE extname='vector'"
```

- **Check:** 0.8 or newer. The HNSW recipe in [COSTS.md](../COSTS.md#a-version-that-is-a-small-share-of-the-table) needs iterative scans (off by default in 0.8, on from 1.0); below 0.8 do not add an HNSW index.

## 11. HSTS

The first-boot checks found no `Strict-Transport-Security` header ([GO-LIVE.md](GO-LIVE.md), step 6).

- **Who, where:** you, the environment's Network settings: turn **HSTS on**.

```shell
curl -sI https://context9.example.com/up
```

- **Check:** the headers include `strict-transport-security`.

## 12. Alerts webhook (optional)

- **Who, where:** you. Set `ALERT_WEBHOOK_URL`, redeploy, and send it a message of your own to see where it lands. Without it, `/admin/status` is where problems show.

## 13. Hostile traffic again

- **Who, where:** you, on your machine, from the repository.

```shell
deploy/hostile.sh --remote https://context9.example.com
```

- **Check:** every line is PASS. Check 1 failed at first boot on the script's own margin, which is fixed.
- If on-demand is still off: it goes on only after two different networks show independent `X-RateLimit-Remaining` counters ([GO-LIVE.md](GO-LIVE.md), step 8).
