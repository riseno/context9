# Launching milestone 6 on the live server

**Performed by the owner only. Not done by the implementer.** No agent runs any step of this file.

These are the production steps for milestone 6 on `https://context9.example.com`, in order. "Commands tab" is the environment's Commands tab on Laravel Cloud. [GO-LIVE.md](GO-LIVE.md) has the settings from the first launch, [RUNBOOK.md](RUNBOOK.md) what to do when something fails, [COSTS.md](../COSTS.md#the-seeded-launch-corpus) the money.

**Read before seeding (step 8):**

- **Docs sites are on by default** and no eval number vouches for them. Decide in step 7.
- **No off-platform backup on Starter at this size.** The dump is 1.39 GB at 200 seeds and 1.81 GB at 260; Flex 2 GiB has disk for about 0.3 GB. `backup:run` will fail and raise `backup_failed`. Choose first: [COSTS.md](../COSTS.md#the-off-platform-backup-does-not-fit).
- **The cap is decided: seed 260, `LIBRARY_CAP=300`.** 260 libraries at the sample's mean do not fit in the memory of 1 CU (104 %), so reads may get slower.
- **Raise the Cloud spending limit ($60) before choosing any option in COSTS.md that costs more.**

## 1. Merge and push

- **Who, where:** you, on your machine. This is your go: it is the first time milestone 6 leaves it.

**First, decide who authors the history** ([GO-PUBLIC.md](GO-PUBLIC.md), step 1). This machine's default git identity is the employer address, and a pushed commit keeps the address it was made with. Set the address you chose for this repository; the merge here, and every later commit and tag, then use it:

```shell
git config user.email <chosen-address>
```

Then, in the checkout that has `main` (it may be far behind `origin/main`, so fast-forward it before merging):

```shell
git checkout main
git fetch origin
git merge --ff-only origin/main && git merge --no-ff m6-launch   # stop if the fast-forward fails
git log -1 --format='%ae %ce'
```

Both addresses of the last line must be the chosen one. If they are not (a `GIT_AUTHOR_EMAIL` or `GIT_COMMITTER_EMAIL` variable overrides the setting), fix that and run `git commit --amend --no-edit --reset-author`. Only then:

```shell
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

**Versioned doc folders can drop content from `latest` here.** A run now takes every versioned folder (`docs-v3` beside `docs`, Docusaurus' `versioned_docs/version-X`) out of `latest`:

- A folder whose version already exists, or that does not fit under `INGEST_MAX_VERSIONS`, becomes no version: it is **indexed nowhere**. An on-demand library's folders are dropped the same way.
- With Docusaurus, `docs/` is usually the unreleased "next" docs, and is then **served as `latest`**; the released ones move to their `vX` versions.

Each run records what it skipped. Read it after the re-indexes:

```shell
psql "$DATABASE_URL" -c "SELECT l.slug, v.label, w FROM index_runs r JOIN library_versions v ON v.id = r.library_version_id JOIN libraries l ON l.id = v.library_id CROSS JOIN LATERAL json_array_elements_text(r.stats->'warnings') w WHERE w LIKE '%versioned doc folder%'"
```

If a library lost docs you need, set `INGEST_VERSIONED_FOLDERS=false`, redeploy and re-index it (that applies to every library).

## 6. Check the seed list

- **Who, where:** you, Commands tab or your machine with `GITHUB_TOKEN` set. It only reads GitHub, and takes about 6 minutes.

```shell
context9-server seed:check
```

- **Check:** `300 entries, 0 stale.` For a stale entry, fix `seed/libraries.json` by a commit and deploy (the list is built into the server).

## 7. The cap and the docs sites

- **Who, where:** you, the environment's Variables. Redeploy if you changed anything, so the workers see it too.

**The cap.** Decided: `LIBRARY_CAP=300`, `SEED_RESERVE` unset (40), so seeding stops at 260 and 40 places stay for on-demand lookups and approvals.

**Docs sites: decide before seeding.** A library you add whose repository docs are thin also gets up to 120 pages of its docs site; 278 of the 300 seeds name one.

- The eval cannot credit site pages, and the one measurement with a site dropped: serde with https://serde.rs/ went from hit@1 0.889 to 0.556 and from MRR 0.903 to 0.632 ([RESULTS.md](../eval/RESULTS.md)). [DOCS-SITE.md](../m6/DOCS-SITE.md) shows what a site answers that its repository cannot.
- A site's content licence is not checked (risk R7). `typescript` has no `docsUrl` for this reason; the other sites were not checked.

Either accept both, or set `DOCS_SITE_MAX_PAGES=0` before seeding, which crawls no site. To turn sites on later, unset it, redeploy, and run `library:reindex` for each library listed by:

```shell
psql "$DATABASE_URL" -c "SELECT slug FROM libraries WHERE docs_url IS NOT NULL"
```

A repository that gets a new commit is re-indexed on its own, and then gets its site without being asked.

**Check:** `/funding` cannot show this: its cap is `funding/ledger.json`'s, built into the server. Ask the seeder, which reads `LIBRARY_CAP`, in the Commands tab, with `GITHUB_TOKEN` set (it changes nothing):

```shell
printenv LIBRARY_CAP SEED_RESERVE DOCS_SITE_MAX_PAGES
psql "$DATABASE_URL" -c "SELECT count(*) FROM libraries WHERE state NOT IN ('disallowed', 'redirect')"
context9-server library:seed --dry-run
```

`printenv` prints `300`, then `0` only if you turned sites off. The dry run ends with `stopped at the cap: N added`, and N plus the count is **260**. No such line, or another sum, means the cap is not what you decided.

## 8. Seed

- **Who, where:** you, Commands tab. Both queue workers up, `GITHUB_TOKEN` set. Read [RUNBOOK.md](RUNBOOK.md#seeding) first.

- Step 7's dry run is the one to read. Then the first 200 only:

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
