# What the prune commands free

Measured 2026-12-27. Scratch database: the M6 eval dump (django among its libraries) plus
fastapi, typescript-eslint and pandas indexed by the code at `a685431`, which has none of the M7
ingest rules. Those three have random unit vectors of 768 dimensions in place of model
embeddings (same bytes; the other libraries have real ones).

## Snippets per library

| library (default version) | before | removed by history | removed by translations | after | fresh M7 index |
| --- | --- | --- | --- | --- | --- |
| /fastapi/fastapi | 20637 | 829 | 17846 | 1962 | 1769 |
| /typescript-eslint/typescript-eslint | 8338 | 5614 | 0 | 2724 | 2696 |
| /django/django | 10453 | 2705 | 0 | 7748 | 7744 |
| /pandas-dev/pandas | 5083 | 2662 | 0 | 2421 | 2421 |
| /tj/commander.js | 498 | 132 | 145 | 221 | 221 |
| /psf/requests | 392 | 110 | 0 | 282 | 278 |
| /burntsushi/ripgrep | 291 | 21 | 0 | 270 | 270 |
| /pallets/click | 653 | 19 | 0 | 634 | 634 |

Nine other versions (zod, zod v3, serde, ky, chalk, picocolors, tomli, itsdangerous, markupsafe)
lose nothing. In all, 48712 snippets become 18629. Every version's `total_snippets` and
`total_tokens` matched its rows afterwards, and a second `--apply` of each command freed 0.

"Fresh M7 index" is the same eight repositories at the same commits indexed by this code. Compared
snippet by snippet (path, title, content), the pruned database holds every snippet of the fresh
one. What it holds beyond that (229 snippets) is test and fixture files, which neither command
removes; a re-index does.

## Database size

| step | `pg_database_size` | `snippets` with indexes and TOAST | `snippets` heap |
| --- | --- | --- | --- |
| before | 325.6 MB | 314.5 MB | 68.3 MB |
| after both prunes | 325.6 MB | 314.5 MB | 68.3 MB |
| after `VACUUM snippets` | 325.6 MB | 314.5 MB | 68.3 MB |
| after `VACUUM (FULL) snippets` (0.5 to 2.4 s) | 122.9 MB | 111.7 MB | 23.7 MB |

- A delete and a plain `VACUUM` give the disk nothing back; the space is reused by later runs.
- Only `VACUUM (FULL) snippets` shrinks the files. It holds an `ACCESS EXCLUSIVE` lock, so every
  query on `snippets` waits until it ends, and it needs free disk for the new copy. 0.5 to 2.4 s here (two runs) for
  112 MB; expect it to grow about in step with the size.
- The commands reported 141.5 MB of rows (53.8 history, 87.7 translations). That is row bytes
  from a sample; the files shrank by 202.8 MB, indexes included.
- Both prunes took under 5 s each (at this size; see below for production's).

## Time at production's size on 0.25 CPU

Measured 2026-12-27, with the index on `snippets.document_id`. The M6 eval dump copied 23 times
over (337,042 snippets, 19,964 documents, 322 versions, 388 MB of `snippets` heap, 1,837 MB
database); Postgres 17 limited to 0.25 CPU and 1 GB of memory, 128 MB `shared_buffers`; the
command itself ran on the host.

| step | time |
| --- | --- |
| the migration that builds the index | 1.7 s |
| `library:prune-history` (dry run) | 5.2 s |
| `library:prune-history --apply` (68,701 snippets, 9,016 documents) | 18.1 s |
| the same again (frees 0) | 6.1 s |
| `library:prune-translations --apply` (3,335 snippets, after the history prune) | 7.9 s |

Production is not this: it reads from Neon's storage when its cache is cold, and its corpus is
many different libraries with more translated pages than these copies have. Without the index each
deleted document scans the whole table (34 ms each at 300,000 rows on two full CPUs, measured by
the M7 review), so the same delete would have taken many minutes.

## Running it in production

1. `context9-server library:prune-translations` and `library:prune-history`: dry runs.
2. Note the point-in-time restore timestamp before `--apply`.
3. The same two with `--apply`. A library being indexed is reported (`busy`, or a staged
   generation), left, and counted on the last line; run the command again once the queues are idle.
4. If the disk is wanted back, at a quiet time: `VACUUM (FULL) snippets`.

`library:prune-translations` goes by path alone (`docs/ja/`, `README.zh.md` and the like, in a
git repository's files; never under `site/`). Non-English pages that only the content rule catches
are removed by a re-index, not by prune: the stored text is not the raw file that rule judges.

Translated pages also stay, with a line saying why, where no root README is indexed (a docs folder
version, a `folders` setting) or the library has no English docs.
