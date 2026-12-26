# Backups and the restore drill

Two copies of the database, for two different losses:

| | Cloud's point-in-time restore | The encrypted dump outside Cloud |
| --- | --- | --- |
| Protects against | a bad migration, a deleted row, a corrupted table, a bad deploy | losing the Cloud account or organisation, or Cloud itself |
| Does not protect against | losing the account or organisation: the history lives inside it | anything the dump's age allows: up to a day of changes |
| Recovery point | seconds | up to 24 hours |
| Held by | Laravel Cloud (Serverless Postgres) | a bucket of yours (Cloudflare R2, Backblaze B2, anything S3-compatible) |
| Costs | history storage, per GB-month (**rate unverified**: Cloud's pricing page gives no figure) | the bucket's storage; free tiers below |

## Cloud point-in-time restore (the primary)

Serverless Postgres keeps 0 to 30 days of history. Use **7 days**, the "Prod" preset, set when the database is created (GO-LIVE step 3). The earliest restorable moment is shown on the database's page: note it after the first deploy.

**Restoring** (the owner, in the Cloud console; nothing here is automated):
1. Stop the damage first. Set the App cluster to maintenance, or turn off the worker clusters' queue workers, so nothing writes while you decide.
2. In the database's page, choose **Restore**, and a point in time before the damage (the access log's timestamps and `/admin/status` say when it started). A restore **creates a new cluster**; it does not rewind the old one, which stays untouched.
3. Attach the new cluster to the environment in place of the old one, and **redeploy**. `DATABASE_URL` changes; the deploy command runs `migrate --force`, which does nothing when the restored schema is current.
4. Check `/up`, `/ready` and `/admin/status`, and ask one question through `/api/v2/context`.
5. Keep the old cluster until you are sure, then delete it (it bills while it exists).

**RPO** is seconds. **RTO** is the restore itself plus a deploy: minutes to tens of minutes, **unverified** (Cloud documents no duration; the first real restore settles it, and the owner records it here). History storage cost is **unverified**; Neon, which Serverless Postgres is, lists history at about $0.20 per GB-month, so allow $0.10 to $0.35 per GB-month. The history is the changed data of 7 days: a re-index rewrites a version's vectors, so a heavy week can hold about as much as the database itself (the eval corpus is 196 MB for 12,698 snippets, about 15 KB a snippet with indexes: 100 libraries are about 1.6 GB, history at most about $0.60 a month).

## The encrypted copy outside Cloud (the second)

**Off on Cloud since 2026-12-26:** point-in-time restore is the only backup there. [RUNBOOK.md](RUNBOOK.md#operating-on-laravel-cloud), "Back up", says how to bring this copy back.

`backup:run` (the scheduler runs it daily at 03:15 UTC, on one runner) dumps the database with `pg_dump`, encrypts it to the public gpg key `BACKUP_GPG_PUBLIC_KEY`, and uploads it to `$BACKUP_S3_ENDPOINT/$BACKUP_S3_BUCKET/context9-<UTC timestamp>.dump.gpg` with `curl --aws-sigv4`. It needs only what Cloud's Rust image has (`pg_dump` 18, `gpg`, `curl`); the self-host image installs the same. It does nothing without `BACKUP_S3_ENDPOINT`. A failure or a run past `BACKUP_TIMEOUT_SECONDS` (default 1800) logs an error without secrets and raises the `backup_failed` alert once.

The dump leaves out the data of `cache`, `cache_locks`, `sessions` and `jobs`, which a restore rebuilds on its own. The script writes the encrypted dump once, never a plain copy: `pg_dump` feeds `gpg` through a pipe, so the disk holds one encrypted dump while it runs.

**The keys.** Make the keypair on your own machine, and put only the public half on Cloud:

```
gpg --quick-generate-key 'context9 backups' default default never
gpg --armor --export 'context9 backups' > context9-backup-public.asc      # BACKUP_GPG_PUBLIC_KEY
gpg --armor --export-secret-keys 'context9 backups' > context9-backup-private.asc   # keep offline, in two places
```

The private key never sits on Cloud, in the repository or in a bucket: without it the dumps cannot be opened, and with it anyone holding a dump can read the database (which holds GitHub ids and logins and nothing else personal). Give the bucket's access key the narrowest scope it can have: write to this one bucket (the restore uses a second, read key on your machine).

**Retention** is the bucket's lifecycle rule, not code: no script lists or deletes objects. Set a rule that deletes objects after `N` days (R2: bucket → Settings → Object lifecycle rules → delete after `N` days; B2: Lifecycle Settings → "Keep only the last version" with a days-before-delete). GO-LIVE step 4 does it.

### What it costs, and what fits

Measured on the eval corpus (12 libraries, 12,698 snippets at 1024 dimensions, `pg_dump -Fc` with the exclusions above, the table data of `snippets.embedding` included):

| | Bytes |
| --- | --- |
| The whole dump | 57,346,115 |
| The dump with `snippets.embedding` set to NULL | 3,991,559 |
| So the embeddings, per snippet | 4,202 (4.1 bytes a dimension: text floats compress poorly) |
| The rest, per snippet | 314 |
| **A snippet at 1024 dimensions (hosted)** | **4,516** |
| A snippet at 768 dimensions (self-host; the same corpus embedded by nomic, 52,727,206 bytes measured in the rehearsal) | 4,152 (nomic's floats print with more digits, about 5.0 bytes a dimension) |
| gpg without compression (`-z 0`) | adds under 0.01 % (57,352,629 for the dump above) |

The average library of the eval corpus has 1,058 snippets (django alone has about 10,000; Task 24 measures the median). From that, per daily dump (hosted, 1024 dimensions):

| Corpus | Snippets | One dump | 7 days stored | 14 days | 30 days |
| --- | --- | --- | --- | --- | --- |
| 12 libraries (measured) | 12,698 | 57 MB | 0.4 GB | 0.8 GB | 1.7 GB |
| 100 libraries | 105,800 | 478 MB | 3.3 GB | 6.7 GB | 14.3 GB |
| 500 libraries | 529,000 | 2.39 GB | 16.7 GB | 33.4 GB | 71.7 GB |
| 1,000,000 snippets | 1,000,000 | 4.52 GB | 31.6 GB | 63.2 GB | 135.5 GB |

**Verdict.** The free tiers are 10 GB-month on R2 and 10 GB on B2. With **7 days of retention** the copy stays free up to 10 GB / 7 = 1.43 GB a dump, which is about **316,000 snippets, about 300 libraries**. At 14 days the limit is about 150 libraries, and at 30 days about 70. Past that, the choices and their costs: a shorter retention (3 days fits about 700 libraries); R2's price beyond the free tier ($0.015 per GB-month, a rate from R2's pricing page: **unverified here**, so 20 GB over costs about $0.30 a month); or leaving the embeddings out, which `pg_dump` cannot do for one column, only for a whole table: excluding the data of `snippets` leaves a dump of a few megabytes, and a restore then re-indexes every library, at about 12 hours a million snippets for one worker (Task E2: 12,698 snippets in 9 minutes) and about $1.30 per million snippets on OpenRouter (E2's token count, $0.01 per million tokens). Set the lifecycle rule to 7 days.

**Egress** from Cloud is one dump a day: 478 MB a day is 14.3 GB a month for 100 libraries. Cloud's bandwidth allowance (100 GB a month for a 1 GiB Flex instance, pro rata per running second; the figure for other sizes is **unverified**) covers it, and an overage is $0.10 per GB. R2 and B2 charge nothing for ingress.

**The instance's disk.** The encrypted dump is written to `TMPDIR` on the instance that runs the scheduler (the `indexing` worker cluster on Growth, the App cluster on Starter), whose disk is 512 MB per 1 GB of memory. With two 200 MB clones live (LARAVEL-CLOUD.md, "Disk and timeouts") and 300 MB for the application, a 2 GB instance (1 GB of disk) has about 300 MB for the dump: **about 66,000 snippets, about 60 libraries**. A 4 GB instance (2 GB of disk) holds about 288,000 snippets, about 270 libraries. A backup that does not fit fails with "No space left on device", exits non-zero and alerts; the rows are never at risk, but there is then no off-platform copy. Beyond that, choose the bigger instance for the cluster that runs the scheduler, or the table-data exclusion above.

## The restore drill

`deploy/restore-drill.sh <object-or-file> <private-key-file>` proves a backup serves. Run it on your own machine (docker, gpg and curl; a `context9-server` binary, `CONTEXT9_BIN`) with the bucket's read key in `BACKUP_S3_ENDPOINT`, `BACKUP_S3_BUCKET`, `BACKUP_S3_ACCESS_KEY_ID` and `BACKUP_S3_SECRET_ACCESS_KEY`:

1. It fetches the object (a `curl --aws-sigv4` GET) and decrypts it, or takes a file you give it.
2. It restores it into a throwaway `pgvector/pgvector:pg17` container named `context9-m5-drill-pg`, on `127.0.0.1:55471`.
3. It runs `context9-server migrate:status` (every migration must be `ran`) and counts `libraries`, `library_versions` and `snippets`.
4. It boots the server against the restored database on port 18171 and answers one `query-docs` for the biggest library (from full text: the embedder is left unreachable).
5. It prints the elapsed time and the counts, and removes the container.

`deploy/restore-drill.sh --selftest` does it all with throwaway pieces under `$DRILL_DIR` (by default `context9-restore-drill/` in `$TMPDIR`, else `/tmp`): a gpg keypair, an S3-compatible server (Versity's gateway, as quay.io's MinIO image would not pull on the build machine), and a source database with fixture rows; it runs `backup.sh`, then the drill on that object, and compares the counts. It needs the tools image (`docker buildx build --target runtime-tools -t context9:m5-backup-tools .`) and a built `context9-server`.

To restore **for real** after losing Cloud: create a Postgres 17 database with pgvector wherever the server will run, `pg_restore --no-owner -d <database> <decrypted dump>` into it (a dump written by the script has no seek table, so use one process, not `-j`), point `DATABASE_URL` at it, run `context9-server migrate --force`, and start the server and the workers. Sessions, cache and queued jobs start empty: people sign in again, and the scheduler re-queues what is due.

### Drill record

| Date | Object | Source | Elapsed | libraries / versions / snippets |
| --- | --- | --- | --- | --- |
| 2026-12-25 | `context9-20261225T105654Z.dump.gpg` (69,448 bytes) | `--selftest` fixture, via the S3 server | 5 s | 2 / 3 / 30, equal to the source |
| 2026-12-25 | `context9-20261225T115724Z.dump.gpg` (52,727,206 bytes) | the Cloud-like rehearsal: `backup:run` inside the worker container to the S3 stand-in, fetched from it | 7 s | 13 / 22 / 12,698; `query-docs` for `/django/django` answered 20,887 bytes |
| 2026-12-25 | `eval-b.dump.gpg` (57,352,629 bytes) | the eval corpus at 1024 dimensions, encrypted by hand | 8 s | 12 / 12 / 12,698; `query-docs` for `/django/django` answered 20,887 bytes |
