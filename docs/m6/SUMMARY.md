# Milestone 6: summary

**Prepared for launch and for going public. Neither has happened:** nothing was pushed, deployed, tagged, published or signed up for, and production was only read. The owner's steps are [LAUNCH.md](../ops/LAUNCH.md) and [GO-PUBLIC.md](../ops/GO-PUBLIC.md), and nowhere else. The loose ends M6 started with are in [REVIEW-LEDGER.md](REVIEW-LEDGER.md), checked by `tests/m6_ledger.rs`. An independent review (Task 28) follows this close-out.

## What was built

| Task | Built | Evidence | Commits |
| --- | --- | --- | --- |
| 1 | CI installs rustfmt and clippy; Node pinned to 22 | `tests/deploy_files.rs`; `actionlint` | `c28a0fd` |
| 2 | `hostile.sh` check 1 allows for the refill during its own run | `hostile_check_1_allows_for_the_time_it_took` | `681f829`, `40ab031` |
| 3 | `library:adopt` | `tests/library_commands.rs` | `1a4c748` |
| 4 | `/admin` moderation actions as resources | `tests/moderation.rs` | `6602648` |
| 5 | Self-host trusts Caddy's address only | `self_host_trusts_only_the_edge`; transcript below | `9f659fb` |
| 6 | HNSW recall for a small-share version, measured | [COSTS.md](../COSTS.md), `bench_small_share_hnsw` | `f901572`, `3065549` |
| 7 | `eval:run --strict`, answer tokens, an eval stack of its own | `tests/eval_run.rs`, `scripts/eval-m6.sh` | `6fcdb86`, `b689ec8` |
| 8 | The answer is capped by rendered tokens; `tokens` raises it | [RESULTS.md](../eval/RESULTS.md) | `bbdb4ce` |
| 9 | `docs_url` and `docs_folder` | one migration | `a60a4ca` |
| 10 | The seed list's schema and validator | `tests/seed_list.rs` | `c3f3ee2` |
| 11 | A snippet without a heading takes its document's title | 16 untitled snippets to 0 | `be72147` |
| 12 | The text answer has one block per section | `crates/context9-core/tests/format.rs`; Context7's client read it | `c85a88d` |
| 13 | A versioned doc folder is an older version | zod rows below | `bf89726`, `759043d` |
| 14 | A docs site is indexed beside thin repository docs | [DOCS-SITE.md](DOCS-SITE.md) | `f168684` |
| 15 | The 300-library seed list | `seed/README.md`, `seed/EXCLUDED.md` | `61098e9`, `7655cb7`, `ec1aa8e` |
| 16 | `library:seed`, resumable and capped | `tests/seed_command.rs` | `141bc37`, `0ec6490` |
| 17 | `seed:check` | 300 entries, 0 stale ([SEED-REHEARSAL.md](SEED-REHEARSAL.md)) | `75e9a90`, `ce90725` |
| 18 | Seeding rehearsed on 30 entries | [SEED-REHEARSAL.md](SEED-REHEARSAL.md) | `6ca22e9`, `be941d5`, `1572df4`, `302fa4b` |
| 19 | A release workflow that only makes drafts | `tests/release_files.rs` | `6b2f0d5`, `8a12146` |
| 20 | [RELEASING.md](../RELEASING.md), rehearsed locally | [RELEASE-REHEARSAL.md](RELEASE-REHEARSAL.md) | `edee2e8`, `05a5dae` |
| 21 | The seeded corpus's cost | [COSTS.md](../COSTS.md#the-seeded-launch-corpus) | `acc7b9a`, `b09ef05` |
| 22, 23 | LICENSE, README, client guides, policies, templates, dependabot | `tests/public_docs.rs`; quickstart below | `b0eeb62`, `abf48fc`, `5f030ef` |
| 24 | The tree scrubbed for publication | `tests/public_tree.rs` | `5fc158c`, `dafeebe`, `63483ab` |
| 25 | History scan and author check: no secret found | [HISTORY-SCAN.md](HISTORY-SCAN.md) | `a6415d5`, `4c8a781` |
| 26 | Dependency audit | [AUDIT.md](AUDIT.md) | `e344941`, `a7d3d37` |
| F1 to F5 | FUNDING.yml, funding.json, `/funding`, `/sponsors`, the pitch | `tests/funding.rs` | `f4b6e01`, `7f721c0`, `9ac3eca`, `9391289`, `55538ab`, `9dbf428`, `25f34f7` |
| 27 | The owner's lists, the ledger, this summary | `tests/m6_ledger.rs` | the commit that adds this file |

## Eval, before and after

B1 is the ranking before M6, on the same stack. Every row, from [RESULTS.md](../eval/RESULTS.md), "M6":

| run | split | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms | answer tok | answer tok p95 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| M6 B1 (before) | all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.916 | 0.192 | 0.042 | 36 | 62 | 4811 | 6311 |
| M6 B1 (before) | tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.914 | 0.194 | 0.039 | 36 | 63 | 4832 | 6322 |
| M6 B1 (before) | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.928 | 0.185 | 0.055 | 37 | 42 | 4705 | 6229 |
| M6 task 8 (rendered budget) | all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.907 | 0.190 | 0.045 | 35 | 59 | 4311 | 4986 |
| M6 task 8 (rendered budget) | tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.905 | 0.191 | 0.043 | 35 | 59 | 4329 | 4986 |
| M6 task 8 (rendered budget) | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.920 | 0.186 | 0.055 | 35 | 41 | 4222 | 4959 |
| M6 task 11 (fallback titles) | all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.907 | 0.190 | 0.045 | 36 | 61 | 4312 | 4986 |
| M6 task 11 (fallback titles) | tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.905 | 0.190 | 0.043 | 36 | 61 | 4330 | 4987 |
| M6 task 11 (fallback titles) | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.920 | 0.186 | 0.055 | 38 | 55 | 4221 | 4959 |
| M6 task 12 (one block per section) | all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.910 | 0.193 | 0.044 | 36 | 60 | 4226 | 4994 |
| M6 task 12 (one block per section) | tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.908 | 0.194 | 0.042 | 36 | 62 | 4244 | 4995 |
| M6 task 12 (one block per section) | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.922 | 0.190 | 0.055 | 36 | 43 | 4135 | 4992 |
| M6 close (final) | all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.910 | 0.193 | 0.044 | 72 | 99 | 4226 | 4994 |
| M6 close (final) | tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.908 | 0.194 | 0.042 | 72 | 99 | 4244 | 4995 |
| M6 close (final) | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.922 | 0.190 | 0.055 | 72 | 95 | 4135 | 4992 |
| M6 close (final, with zod) | all | 137 | 0.591 | 0.774 | 0.839 | 0.927 | 0.810 | 0.708 | 0.775 | 0.913 | 0.192 | 0.042 | 73 | 99 | 4266 | 4995 |

Versioned folders (Task 13, zod) and the serde.rs docs site (Task 14, not turned on in the corpus):

| run | questions | n | hit@1 | hit@3 | hit@5 | hit@10 | MRR |
| --- | --- | --- | --- | --- | --- | --- | --- |
| folder logic off | Zod 4 | 7 | 0.143 | 0.571 | 0.571 | 0.714 | 0.351 |
| folder logic on | Zod 4 | 7 | 0.143 | 0.571 | 0.714 | 0.714 | 0.398 |
| folder logic off | Zod 3 (`version=v3`) | 3 | 0.333 | 0.667 | 0.667 | 0.667 | 0.500 |
| folder logic on | Zod 3 (`version=v3`) | 3 | 0.333 | 0.667 | 0.667 | 0.667 | 0.500 |

| run | split | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms | answer tok | answer tok p95 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| zod, off | /colinhacks/zod | 10 | 0.200 | 0.600 | 0.600 | 0.700 | 0.450 | 0.396 | 0.556 | 0.950 | 0.132 | 0.021 | 44 | 53 | 4850 | 5000 |
| zod, on | /colinhacks/zod | 10 | 0.200 | 0.600 | 0.700 | 0.700 | 0.550 | 0.429 | 0.556 | 0.944 | 0.182 | 0.022 | 41 | 47 | 4773 | 5000 |

| serde, 9 questions | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | answer tok |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| repository only | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 1.000 | 0.875 | 0.016 | 1932 |
| with the site | 0.556 | 0.667 | 0.778 | 0.889 | 0.722 | 0.632 | 1.000 | 0.970 | 0.126 | 4943 |

**The final gate exits 1 on duplicate share and history share, and on nothing else**: the owner kept the rendered-token cap (2026-12-26). In each of these rows the duplicate or history tokens fell or held while the answer shrank more. `eval/baseline.json` and the gate are unchanged, as not every metric is at least the old value.

| group | metric | baseline share | now | baseline tokens (part / all) | now (part / all) |
| --- | --- | --- | --- | --- | --- |
| all | duplicate | 0.1924 | 0.1930 | 87,923 / 456,881 | 81,386 / 421,725 |
| all | history | 0.0419 | 0.0440 | 17,507 / 417,583 | 17,009 / 386,964 |
| split holdout | duplicate | 0.1850 | 0.1896 | 13,850 / 74,851 | 13,055 / 68,838 |
| split holdout | history | 0.0550 | 0.0551 | 3,843 / 69,869 | 3,573 / 64,821 |
| split tune | history | 0.0393 | 0.0417 | 13,664 / 347,714 | 13,436 / 322,143 |
| /burntsushi/ripgrep | history | 0.0172 | 0.0192 | 853 / 49,573 | 832 / 43,355 |
| /django/django | duplicate | 0.1068 | 0.1098 | 7,537 / 70,576 | 6,612 / 60,242 |
| /pallets/click | duplicate | 0.1956 | 0.2002 | 9,889 / 50,550 | 9,254 / 46,226 |
| /pallets/itsdangerous | duplicate | 0.2509 | 0.2524 | 9,243 / 36,842 | 9,243 / 36,614 |
| /pallets/itsdangerous | history | 0.0479 | 0.0483 | 1,608 / 33,535 | 1,608 / 33,307 |
| /psf/requests | duplicate | 0.3255 | 0.3263 | 16,101 / 49,473 | 14,394 / 44,115 |
| /sindresorhus/ky | duplicate | 0.2712 | 0.2796 | 13,548 / 49,952 | 12,438 / 44,490 |
| /tj/commander.js | duplicate | 0.1520 | 0.1628 | 6,210 / 40,864 | 6,210 / 38,148 |

## The client's address on the self-host profile (Task 5)

A scratch stack of the production compose file (image of the M5 release; the change is configuration), Caddy on `127.0.0.1:443`:

```
$ docker inspect: c9 addresses
server 172.28.0.136   worker 172.28.0.133   worker-ondemand 172.28.0.132   scheduler 172.28.0.131
query-embeddings 172.28.0.135   embeddings 172.28.0.134   caddy 172.28.0.2   postgres 172.28.0.129
$ CURL_CA_BUNDLE=<caddy local root> deploy/hostile.sh --remote https://localhost 1
hostile.sh against https://localhost: the subset safe for a deployment (1, 4a, 7, 10, 12)
PASS 1: 20 requests under forged X-Forwarded-For: X-RateLimit-Remaining counted down for the caller (lowest 40, 20 answered, 0s)
1 passed, 0 failed
a through caddy:             200 remaining=59
b through caddy, forged XFF: 200 remaining=59
a again:                     200 remaining=58
c on c9, not caddy, XFF 1.1.1.1: 200 remaining=59
c on c9, not caddy, XFF 2.2.2.2: 200 remaining=58
```

Two callers through Caddy count apart and a forged header changes nothing. A peer that is not Caddy shares one counter whatever it claims. This says nothing about Cloud's proxy.

## The README quickstart (Task 22)

The README's block, run on a 2-CPU engine from a clone of the working tree (the repository is not public, so not `git clone` from GitHub) with port 8097 instead of 8000; the second run took 4 minutes with a warm build cache:

```
+ cp .env.example .env
+ docker compose --profile app build
 Image context9 Built
+ sed -i.bak 's|^APP_KEY=.*|APP_KEY=<generated>|' .env
+ rm .env.bak
+ docker compose --profile app up -d --wait
+ scripts/pull-embedding-model.sh
+ docker compose --profile app exec server context9-server library:add pinojs/pino --sync
Added /pinojs/pino.
Indexed 457 snippets (46213 tokens) at 1cb7c3aeab6883cfa5b7ecdfc1cff6ecd590da40.
+ curl 'http://127.0.0.1:8097/api/v2/context?libraryId=/pinojs/pino&query=redact'
### redact (Array | Object):
Source: https://github.com/pinojs/pino/blob/1cb7c3aeab6883cfa5b7ecdfc1cff6ecd590da40/docs/api.md#redact-array--object
...
```

## Deviations from the brief and the plan

- **The eval gate** exits 1 on two ratios, accepted by the owner (above).
- **serde has no `docsUrl`** in the corpus: with https://serde.rs/ its questions, which expect repository sections only, drop (hit@5 0.889 to 0.778). "Serde's questions improve or hold" is not met.
- **The seed reserve.** The list is 300, seeding stops at 260 under `LIBRARY_CAP=300`. 260 libraries at the sample's mean are 104 % of 1 CU's memory, and the dump no longer fits a Starter instance's disk.
- **The docs site scope:** only for libraries the operator added with thin docs; a site's content licence is not checked (accepted risk R7). A repository's READMEs, licences and changelogs do not count towards "thin", which would have denied 28 seeds their site.
- **Seed entries carry an optional title**, so that `laravel/docs` and `nestjs/docs.nestjs.com` are found by name.
- **Task 8's `eval:run --rendered` was dropped** (answer tokens are always rendered), and a description de-duplication was tried and reverted (`f218570`, `1d67136`).
- **The seed rehearsal** ran 25 libraries with a native Ollama on the GPU, not a container, so it measured no CPU rate.
- **The client guides** are Markdown, not a docs site. Only Claude Code, the stdio binary (against a local stack) and Context7's client (at first boot) were run; the others follow vendor documentation.
- **The release was rehearsed locally**, one platform, with `gh` stubbed. Windows binaries and the extracted crates are not published.
- **Docker.** A drive failure during the milestone left Docker Desktop unavailable; later checks ran on a 2-CPU engine, with native Ollama where embedding speed mattered. Latencies from those runs are not comparable with earlier ones.
- **Self-host compose:** the c9 network moved to `172.28.0.0/24`, its ports became overridable and ingest is a named volume.

## Known limits

- A Docusaurus `docs/` folder is usually the unreleased "next" version, and is served as latest.
- Per-package changelogs can be most of a library (98 % of `aws-sdk-go-v2`), and count towards the caps.
- A docs site is read again only when its repository is indexed again.
- About 4,500 code descriptions in the eval corpus repeat their section's prose.

## Unverified until the owner acts

- The CI run, its `audit` job and container build, the release workflow and its Linux builds: never run on GitHub.
- CI installs no `gitleaks`, so the history scan's test is skipped there.
- That Cloud honours the Node pin; Cloud's pgvector version; `psql` on Cloud's image.
- A real seeding run: its size, duration, cost and failures.
- GitHub login and `/submit` on the live site; private vulnerability reporting (which `SECURITY.md` relies on).
- That two networks count apart on production, so on-demand stays off until shown.
- `funding.json` holds `replace-me@example.invalid`; `riseno` is not enrolled in GitHub Sponsors; `docs/funding/PITCH.md` has placeholders.
- Old commits keep local paths and the work address ([HISTORY-SCAN.md](HISTORY-SCAN.md)).

## Verification at the close

Run on 2026-12-26 on the final tree (documents and `tests/m6_ledger.rs` on top of `25f34f7`), with `-j2`.

```
$ cargo fmt --all --check
exit 0
$ cargo clippy --workspace --all-targets -- -D warnings
exit 0
$ cargo test --workspace
passed 1037 failed 0 ignored 4            (summed over the test binaries; 869, 0, 3 before Task 1)
$ npm ci && npm run types:check && npm run check && npm run build      (Node 26, outside `engines`: npm warns)
pass: All 23 files are correctly formatted
pass: Found no warnings, lint errors, or type errors in 22 files
exit 0
$ npx -p node@22 -- sh -c 'node -v && npm run types:check && npm run check && npm run build'
v22.24.0
exit 0
$ scripts/eval-m6.sh --strict --baseline eval/baseline.json --out eval/runs/m6-final.json
137 questions, every expected section indexed, every licence as expected.
exit 1                                    (duplicate and history share only; the tables above)
$ actionlint
exit 0
$ scripts/public-scan.sh --tree
exit 0
$ scripts/history-scan.sh
278 commits scanned. no leaks found
public-scan patterns in history (not failed): 211 lines
exit 0
$ cargo deny check
advisories ok, bans ok, licenses ok, sources ok
$ deploy/check-compose.sh
check-compose: deploy/compose.prod.yaml resolves with deploy/.env.production.example
$ scripts/check-deploy-step.sh            (a copy pointed at this milestone's test Postgres: the script names M5's)
first run:  30 migrations ran.
second run: No pending migrations found.
a failing migration: exit non-zero, as Cloud needs
```

`npm audit`, which no gate runs, reports two advisories in the lockfile's npm packages: `es-toolkit` 1.52.0 (high) and `semver` (moderate). Neither is changed here.

## Review fixes

The final review (Task 28) asked for these before the owner acts. Accepted follow-ups are in [REVIEW-LEDGER.md](REVIEW-LEDGER.md).

| Finding | Fix | Test |
| --- | --- | --- |
| LAUNCH step 1 would merge as the employer address, onto a local `main` far behind `origin/main` | the author decision comes first; `main` is fast-forwarded; the merge's addresses are checked before the push | none: an owner's list |
| Docs sites are crawled for the seed list by default, unmeasured, and LAUNCH did not say so | LAUNCH step 7 is a decision, with `DOCS_SITE_MAX_PAGES=0` and how to turn sites on later | `ingest_website::a_page_budget_of_zero_crawls_no_site`, `a_reindex_of_the_same_commit_adds_the_site` |
| `typescript`'s `docsUrl` is the site of a CC-BY-4.0 repository left out on licence | removed by `seed/overrides.json` and from `seed/libraries.json`; no other `docsUrl` is the site of a repository the list rejected | `seed_list::typescript_has_no_docs_site` |
| LAUNCH step 7's check could not fail | the seeder's dry run and the count of libraries must add up to 260 | none: an owner's list |
| LAUNCH step 5 did not say what versioned folders take out of `latest` | warned, with the query for the runs' warnings | none: an owner's list |
| GO-PUBLIC's tier names contradicted `/sponsors`; its funding email step broke CI; its history scan saw one branch | the names of `/sponsors`; the `public-scan.allow` line; `--repo` with the remote's URL | none: an owner's list |
| The public scan missed Windows and `/home/<user>/` paths, JSON-escaped ones too | three patterns | `public_tree::the_scan_catches_each_form` |
| `npm audit`: `es-toolkit` and `semver` | lockfile only: 1.54.0 and 7.8.6; `npm audit` reports 0 | `npm run types:check`, `check`, `build` |
| `scripts/check-deploy-step.sh` named M5's container and port | `CONTEXT9_PG_CONTAINER`, `CONTEXT9_PG_PORT` | run against the M6 test Postgres |

## Scratch

Cleanup: see the final report.
