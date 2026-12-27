# M7 baseline

Measured 2026-12-27 on branch `m7-quality` at `d08d3a2` plus this task, which changes no retrieval
or ingest code.

## Tests

`cargo test --workspace`: **1041 passed**, 0 failed, 4 ignored. Later tasks must not drop below it.

At `d08d3a2` itself `public_tree::the_tree_has_nothing_internal` failed on machine paths and an
address in the M7 plan; this task removed them from the plan.

## Running the eval

```
TMPDIR=<scratch> scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json
```

About 1 minute on a 2-CPU Docker engine with a warm cargo target; exits 0 on an unchanged tree.
Arguments go to `eval:run`, so add `--out <file>` to keep the report. The stack's `eval.dump` already holds the
re-indexed corpus, so no re-index is needed. A change to ingest or parsing needs one, through
`EVAL_M7_PREPARE` (the script's header). Re-indexing the six libraries below and adding zod took
about 3 minutes.

## The reference run, `eval/runs/m7-before.json`

The dump is the M6 eval stack's database, then `library:reindex --sync` for ripgrep, chalk, django,
serde, ky and picocolors and `library:add colinhacks/zod --ref v4.6.7`.

| questions | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | answer tok | p95 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| the M6 set | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.910 | 0.193 | 0.044 | 4226 | 4994 |
| with zod's ten | 137 | 0.591 | 0.774 | 0.839 | 0.927 | 0.810 | 0.708 | 0.775 | 0.913 | 0.192 | 0.042 | 4266 | 4995 |
| version-upgrade | 15 | 0.600 | 0.733 | 0.800 | 0.933 | 0.800 | 0.693 | - | 0.900 | 0.055 | - | 4599 | - |
| all | 152 | 0.592 | 0.770 | 0.836 | 0.928 | 0.809 | 0.706 | 0.775 | 0.912 | 0.177 | 0.042 | 4299 | 4995 |

The 127 and 137 rows equal "M6 close (final)" in `docs/eval/RESULTS.md` to the printed digit.
Against `eval/baseline.json` (the run that wrote the file) `--strict` exits 1 on the duplicate and
history share ratios only, the deviation the owner accepted at M6 close. A second run against
`m7-before.json` exits 0.

## The version-upgrade set

`eval/questions/version-upgrade.json`, 15 questions, each naming its library (the loader now takes
a per-question `library` in a file that names none). No library was added to `eval/libraries.json`.

| question | library | expects | rank of first hit |
| --- | --- | --- | --- |
| click-upgrade-1 | /pallets/click | `CHANGES.md` | 7 |
| click-upgrade-2 | /pallets/click | `docs/upgrade-guides.md` | 1 |
| requests-upgrade-1 | /psf/requests | `HISTORY.md` | 2 |
| requests-upgrade-2 | /psf/requests | `HISTORY.md` | 1 |
| ripgrep-upgrade-1 | /burntsushi/ripgrep | `CHANGELOG.md` | 1 |
| tomli-upgrade-1 | /hukkin/tomli | `CHANGELOG.md` | 1 |
| markupsafe-upgrade-1 | /pallets/markupsafe | `CHANGES.rst` | 4 |
| itsdangerous-upgrade-1 | /pallets/itsdangerous | `CHANGES.rst` | 1 |
| django-newer-1 | /django/django | `docs/howto/upgrade-version.txt` | 1 |
| django-newer-2 | /django/django | `docs/howto/mailers-migration.txt` | 6 |
| django-newer-3 | /django/django | `docs/howto/mailers-migration.txt` | 1 |
| django-newer-4 | /django/django | `docs/releases/5.2.txt` | 1 |
| django-newer-5 | /django/django | `docs/releases/5.2.txt` | not returned |
| zod-migrate-1 | /colinhacks/zod | `packages/docs/content/v4/changelog.mdx` | 3 |
| zod-migrate-2 | /colinhacks/zod | `packages/docs/content/library-authors.mdx` | 1 |

## Why five repositories failed

`library:add <repo> --sync` on a scratch database, default ref, 2026-12-27. Logs and `index_runs`
rows are in `$SCRATCH/context9-m7-diagnosis/`. Counts are of the files ingest reads (`.md`,
`.markdown`, `.mdx`, `.ipynb`, `.rst`, outside the default excludes, at most 1 MB) in the same
commit's tree. None of the five has a `context9.json`.

| repository (commit) | `index_runs.error` | warnings | cause |
| --- | --- | --- | --- |
| facebook/react (`599f5cd`) | over the limit of 2000 documentation files | none recorded | 2,057 files, 1,897 of them under test or fixture folders (most in `compiler/packages`); 160 remain without those |
| webpack/webpack (`e3b7ff3`) | over the limit of 2000 documentation files | none recorded | 41,509 files (92 MB beyond the file limit), 41,255 under test or fixture folders, 41,246 of them in `test/fixtures`; 254 remain |
| aws/aws-sdk-js-v3 (`3f67069`) | over the limit of 50000000 bytes of documentation | none recorded | **the byte limit, not the file limit the plan expected**: 1,273 files, 86.8 MB, of which 627 `CHANGELOG.md`-like files hold 71.2 MB; without them 646 files, 15.5 MB. The 7,469 `.txt` test snapshots are not read |
| ruby/rake (`09a299d`) | no documentation files found | none recorded | not a size failure: its docs are 8 `.rdoc` files, which are not read, and no file qualifies |
| spring-projects/spring-boot (`f92bec5`) | none: `finalized`, 2 documents, 6 snippets, 855 tokens | `[]` | does not fail, it finishes empty in effect: 228 `.adoc` files are not read, which leaves 2 Markdown files |
