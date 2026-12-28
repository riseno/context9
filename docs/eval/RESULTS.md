# Eval results

Every ranking change appends its rows here, in the commit that makes the change. A row compares with rows of the same corpus version only (`docs/eval/README.md`, Pinned tags). Splits are Decision 3 of the M4 plan: a question is in `holdout` when the first byte of `sha256(id)` mod 5 is 0, else in `tune`.

## M4 in one table

B0 is the unmodified retrieval on the first corpus, B1 the same retrieval once django's `.txt` docs are indexed (12 more questions), M4 final M4's ranking on B1 (`eval/runs/m4-final.json`), and the last rows the ranking after the M4 review's fixes (`eval/runs/fix-final.json`, now `eval/baseline.json`). What moved M4: one snippet per section (Task 8), release history at 0.3 (Task 9) and 100 candidates (Task 13); the reranker, HNSW and LLM enrichment were measured and dropped (`DECISIONS.md`). What the review changed in the ranking: a section gives its best code snippet and its best prose snippet, not one of them (H2), and the full-text fallback matches any word of the question (M1, which changes nothing while query embeddings succeed). code@10 is the review's metric: of the 80 `api` and `howto` questions, the share whose answer has a code snippet of an expected section among its first ten. B1 and M4 final were run again on the same index for it (`fix-b1.json`, `fix-m4-final.json`; every other number equals their committed reports); B0's corpus is gone, so it has none. Latency differs between runs mostly with what else ran on the machine: B0 and B1 ran beside another stack's indexing, M4 final on a quieter machine, the review's runs on a quieter one still.

| run | split | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| B0 (Task 3) | all | 115 | 0.617 | 0.791 | 0.878 | 0.948 | 0.857 | 0.731 | — | 0.892 | 0.268 | 0.175 | 416 | 1185 |
| B0 (Task 3) | tune | 95 | 0.611 | 0.800 | 0.884 | 0.958 | 0.863 | 0.731 | — | 0.892 | 0.259 | 0.171 | 414 | 1185 |
| B0 (Task 3) | holdout | 20 | 0.650 | 0.750 | 0.850 | 0.900 | 0.825 | 0.729 | — | 0.892 | 0.307 | 0.195 | 446 | 1010 |
| B1 (Task 6) | all | 127 | 0.598 | 0.764 | 0.850 | 0.913 | 0.831 | 0.708 | 0.775 | 0.899 | 0.247 | 0.164 | 466 | 1334 |
| B1 (Task 6) | tune | 106 | 0.594 | 0.774 | 0.849 | 0.915 | 0.830 | 0.709 | 0.791 | 0.900 | 0.239 | 0.160 | 505 | 1334 |
| B1 (Task 6) | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.905 | 0.833 | 0.703 | 0.692 | 0.893 | 0.289 | 0.184 | 367 | 1042 |
| M4 final | all | 127 | 0.622 | 0.787 | 0.874 | 0.945 | 0.850 | 0.737 | 0.500 | 0.937 | 0.000 | 0.066 | 116 | 521 |
| M4 final | tune | 106 | 0.623 | 0.802 | 0.877 | 0.943 | 0.854 | 0.741 | 0.522 | 0.934 | 0.000 | 0.062 | 118 | 521 |
| M4 final | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.715 | 0.385 | 0.951 | 0.000 | 0.086 | 112 | 407 |
| **after the review** | all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.916 | 0.192 | 0.042 | 34 | 50 |
| **after the review** | tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.914 | 0.194 | 0.039 | 33 | 50 |
| **after the review** | holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.928 | 0.185 | 0.055 | 34 | 40 |
| after the review, no embeddings server | all | 127 | 0.307 | 0.520 | 0.622 | 0.764 | 0.579 | 0.447 | 0.550 | 0.930 | 0.084 | 0.049 | 4 | 19 |

Against B1, question by question, 15 first hits are better and none worse, and `eval:run --baseline eval/runs/fix-b1.json --max-drop 0.0` passes for every library, code@10 included. Against M4 final, hit@5 falls 0.874 → 0.850 (three tune questions, markupsafe-escape-1, requests-stream-1 and ripgrep-types-1, each two places down behind an earlier section's code) and MRR 0.737 → 0.730, for code@10 0.500 → 0.800; holdout hit@5 holds at 0.857, holdout MRR is 0.706 against 0.715. The duplicate share counts a section's code after its prose, which the collapse now keeps on purpose; no answer repeats a section's snippet of one kind.

| Problem (M4 plan, then the review) | Number | Before → after |
| --- | --- | --- |
| P1 a section repeated | duplicate share | 0.247 → 0.000 (Task 8) → 0.192 after the review, all of it a section's code beside its prose, which H2 keeps |
| P2 release history at the end of answers | history share, non-version questions | 0.164 (B1; 0.214 once Task 8 freed room in answers) → 0.066 (Tasks 9, 13) → 0.042 after the review. Under the target of 0.05 pooled, but not for small libraries: picocolors 0.363, markupsafe 0.466, tomli 0.116, whose answers run out of documentation and fill with history; and real traffic keeps more history at full weight than the eval's questions (see the version rule below) |
| P3, P4 library order | `resolve_top1` | 8/12 → 12/12 (Task 11), 12/12 after the review; these cases are written by hand with the rule, so they test it rather than measure it |
| P5 Source Reputation | classed other than Unknown | 0/12 → 12/12 (Task 10), 12/12 after the review: 9 High, 3 Medium until each library's next index reads its repository's age |
| P6 on-demand picks | wrong of the recorded names | 3 → 0, the alias list deleted (Task 12); on the review's 10 live names 7 wrong → 0, 49 of 49 as expected (H1) |
| P7 django's `.txt` docs | snippets; django hit@5 | 21 → 10,453; 0.200 → 0.667 (Task 6) |
| P8 third-party licence files | `eval:check` licence column | 11/11 as `libraries.json` expects, ripgrep's `null` unchecked (Task 5) |
| P9 LLM enrichment | hit@5 / MRR, cost | removed: 0.885 / 0.762 → 0.688 / 0.548, 77 times the re-index time (Task 14) |
| P10 reranker, HNSW | hit@5 / MRR / p95 | reranker dropped: MRR 0.737 → 0.668, p95 +20.7 s; HNSW not added (Task 16, `docs/spikes/retrieval-latency.md`) |
| H2 the answering code | code@10 | 0.775 (B1) → 0.500 (M4 final) → 0.800 |
| M1 the full-text fallback | answered / hit@5, no embeddings server | 22 of 127 / 0.094 → 127 of 127 / 0.622 |

What these numbers do not show (the M4 review, M5):

- **The holdout is small.** 21 questions: one question moves its hit@5 by 0.048, so "holdout within 0.01" means "no holdout question changed". The split is a hash of the id, not stratified: ky has no holdout question, and the holdout has one version question.
- **The version rule's widening was fitted to tune.** Task 9 added the words of the four tune version questions Decision 5 missed (`releas`, `version`, `removed`, any number). The holdout cannot test it: both rules catch its one version question, and its hit@5 and MRR are equal under both (0.857 / 0.706), with the history share 0.043 under Decision 5's rule and 0.055 under the wider one. On the review's 15 ordinary agent phrasings 12 read as version questions (`OAuth 2.0`, `port 8080`, `run a database migration`), which keeps their history at full weight: the history share is optimistic for real traffic.
- **M4's token-waste rise was not benign.** 0.899 → 0.937 was mostly the answering sections' code blocks giving their place to other sections (H2), not repeats; with the code back it is 0.916.
- **The enrichment arm (Task 14) was judged by heading match**, so a rewritten title is a miss by construction (31 questions unscored, part of its 0.885 → 0.688). Its removal rests on its cost, 77 times the re-index time, which fails the gate on its own.
- **One expectation was edited after B0:** django-release-1 expects "Background Tasks", words of its own query, instead of "What's new", which no snippet carries. It is first in B1 and in every run since, so no delta depends on it.

## M6

`answer tok` is the rendered text answer's tokens (mean and p95), measured since M6; no earlier row has it. B1 (before) is M5's ranking, unmodified, on the M6 eval stack (`eval/runs/m6-before.json`, `scripts/eval-m6.sh`): every metric but latency equals `eval/baseline.json`'s, question by question.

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

### Task 13: versioned doc folders (2026-12-26)

zod at `v4.6.7` joins the corpus (10 questions: 7 about Zod 4, 3 about Zod 3 asking for `version=v3`); it keeps its Zod 3 docs in `packages/docs-v3` beside `packages/docs`. Its own rows, with the folder logic off (`INGEST_VERSIONED_FOLDERS=false`: one version of 1,956 snippets, and `v3` falls back to it) and on (`latest` 1,149 snippets, `v3` 807). `--split`-less, both `eval/runs/m6-task13*.json`:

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

The 127 original questions equal Task 12's in every metric but latency (`--strict --baseline eval/runs/m6-task12.json` exits 0, zod's ten listed as `only_in_new`). Against `m6-before.json` they fail the same duplicate and history share ratios as after Task 12.

### M6 close: the deviation from the no-drop rule (2026-12-26)

The final run (`EVAL_M6_PREPARE='<library:reindex --sync those six>' scripts/eval-m6.sh --strict --baseline eval/baseline.json --out eval/runs/m6-final.json`) **exits 1, on duplicate share and history share only**: every rank metric equals the baseline's and token waste is better. The owner accepted this on 2026-12-26 and kept the rendered-token cap. In every row below the duplicate or history tokens are at or below the baseline's; the answers hold fewer tokens, so the ratio rose. `eval/baseline.json` and the gate are not changed: a baseline is replaced only when every metric is at least as good.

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

zod's ten questions are not in the baseline and are not compared, nor is answer_tokens, which the baseline did not measure. Latency is not gated; this run used a Docker engine with 2 CPUs.

## Changes

| date | task | corpus | split | metric | before | after | command |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-12-23 | 4 (R0) | resolve fixtures of 2026-12-23 | ranking, operator-vs-ondemand | resolve_top1 | — | 8/12; first is wrong for vue-router (/remix-run/react-router), tanstack router (/remix-run/react-router), widget (/evil/widget), flask (/flask-team/flask) | `cargo test --test eval_resolve_rank -- --nocapture` |
| 2026-12-23 | 4 (R0) | resolve fixtures of 2026-12-23 | source | correct / wrong / none | — | 36 / 3 / 0; wrong: regex → /oracle/graal, rspec → /rust-rspec/rspec, widgetry → /evil/widgetry-tools | `cargo test --test eval_resolve_source -- --nocapture` |
| 2026-12-23 | 5 (P8) | B0 | the 12 corpus libraries | `eval:check` licence column equal to `libraries.json` | — (no check) | 11 / 11; ripgrep's expectation is `null` (its `COPYING` names no licence `license::detect` reads) and it stores GitHub's Unlicense; `LICENSE-THIRD-PARTY` and the like are no longer read as the licence (`tests/license.rs`) | `eval:check` |
| 2026-12-23 | 10 (P5) | B0 index | the 12 corpus libraries | Source Reputation other than Unknown | 0/12 (no trust score stored) | 12/12, all High (operator-added, indexed today): requests 9.05, ripgrep 8.98, commander.js 8.94, click 8.87, ky 8.55, django 8.42, chalk 8.32, itsdangerous 7.94, serde 7.94, picocolors 7.55, tomli 7.40, markupsafe 7.38 | `library:trust` |
| 2026-12-23 | 11 (R1) | resolve fixtures of 2026-12-23 | ranking, operator-vs-ondemand | resolve_top1 | 8/12 | 12/12; fixed: vue-router, tanstack router (a matching name before more stars), widget, flask (the operator's library before a starred on-demand one) | `cargo test --test eval_resolve_rank -- --nocapture` |
| 2026-12-23 | 12 (R2) | resolve fixtures of 2026-12-23 | source | correct / wrong / none | 36 / 3 / 0 | 39 / 0 / 0; regex → /rust-lang/regex, rspec → none (182 vs 128 stars, no clear lead), widgetry → /acme/widgetry; the alias list is gone | `cargo test --test eval_resolve_source -- --nocapture` |
| 2026-12-23 | 12 (R2) | resolve fixtures of 2026-12-23 | source | GitHub API calls per lookup | 0 for the 18 listed names, 2–4 for the others | 2–4 for every name but markupsafe (0: one repository): attrs 4, black 3, click 4, django 2, express 3, fastapi 4, flask 4, httpx 3, numpy 3, pandas 2, picocolors 2, pydantic 2, requests 4, serde 2, sinatra 2, tokio 3, tomli 2, the rest unchanged | same |
| 2026-12-23 | 6 (P1) | B0 → B1 | django | snippets indexed | 21 (README, `.md` and `.rst` files) | 10,453 (1,438,891 tokens; the `.txt` files under `docs/`, read as reST) | `library:reindex /django/django --sync` |
| 2026-12-23 | 6 (P1) | B0 → B1 | django, 15 questions | hit@5 / MRR | 0.200 / 0.156 (3 scored, the 12 `.txt` questions counted as misses) | 0.667 / 0.551 (15 scored) | `eval:run --out eval/runs/t6.json` |
| 2026-12-23 | 6 (P1) | B0 → B1 | all | hit@5 / MRR | 0.878 / 0.731 (115 scored) | 0.850 / 0.708 (127 scored); the 11 other libraries' rows unchanged | same |
| 2026-12-23 | 7 | B1 | all | returned lists equal to B1's | — | 127 / 127; `eval:run --set rrf_k=30` runs | `eval:run --out eval/runs/t7.json`, compared per question with `jq` |
| 2026-12-23 | 7 | — | 100 ranked rows | the Rust stage (`order`, `collapse_sections`), debug build | — | p50 0.6 ms, p95 1.4 ms, max 4.6 ms over 1,000 runs; `bench_100k` p50 271 ms, p95 407 ms under a load average of ~25 (spike: 233 / 276 ms) | a one-off timing test, not kept |
| 2026-12-23 | 8 (P3) | B1 | all | duplicate share / token waste | 0.247 / 0.899 | 0.000 / 0.936 (`RETRIEVAL_PER_SECTION=1`; waste rises as the budget a section's repeats took goes to other sections) | `eval:run --out eval/runs/t8.json` |
| 2026-12-23 | 8 (P3) | B1 | tune | hit@5 / MRR | 0.849 / 0.709 | 0.877 / 0.720 | same |
| 2026-12-23 | 8 (P3) | B1 | holdout | hit@5 / MRR | 0.857 / 0.703 | 0.857 / 0.713 | same |
| 2026-12-23 | 9 (P2) | B1 | non-version questions | history share | 0.214 (after Task 8) | 0.134 (`RETRIEVAL_HISTORY_WEIGHT=0.3`); not below 0.05: weights never filter, so history still fills the end of an answer when the version has little else on the topic | `eval:run --out eval/runs/t9.json` |
| 2026-12-23 | 9 (P2) | B1 | version questions | hit@5 / MRR | 0.917 / 0.797 | 0.917 / 0.797 | same |
| 2026-12-23 | 9 (P2) | B1 | tune | hit@5 / MRR | 0.877 / 0.720 | 0.877 / 0.741 | same |
| 2026-12-23 | 9 (P2) | B1 | holdout | hit@5 / MRR | 0.857 / 0.713 | 0.857 / 0.715 | same |
| 2026-12-23 | 13 | B1 | tune | hit@5 / MRR | 0.877 / 0.741 (after Task 9) | 0.877 / 0.741 (`RETRIEVAL_CANDIDATES=100`, the rest unchanged) | `eval:run --out eval/runs/t13.json` |
| 2026-12-23 | 13 | B1 | holdout | hit@5 / MRR | 0.857 / 0.715 | 0.857 / 0.715 | same |
| 2026-12-23 | 13 | B1 | non-version questions | history share / token waste | 0.134 / 0.936 | 0.066 / 0.937; p50 285 ms, p95 1054 ms | same |
| 2026-12-24 | 14 (P9) | B1, enriched copy | the 96 questions both arms score | hit@5 / MRR / waste | 0.885 / 0.762 / 0.934 (without) | 0.688 / 0.548 / 0.950 (with llama3.2; 31 more questions lose their expected section to a rewritten title) | `eval:run --out eval/runs/t14-with.json` on `context9_eval_enrich` |
| 2026-12-24 | 14 (P9) | B1 | all 12 libraries | re-index time | 57 s (without) | 4,376 s (with): removed, `DECISIONS.md` | `library:reindex <slug> --sync` per library |
| 2026-12-24 | 15 (P8) | B1 | all / tune / holdout | MRR | 0.737 / 0.741 / 0.715 (without) | 0.668 / 0.640 / 0.807 (bge-reranker-base, 60 s timeout); p95 1,054 → 21,766 ms: dropped, `DECISIONS.md` | `RERANK_ENABLED=true RERANK_TIMEOUT_MS=60000 eval:run --out eval/runs/t15-with.json` |
| 2026-12-24 | 15 (P8) | B1 | all | hit@5 / MRR, p95 | 0.874 / 0.737, 1,054 ms | 0.874 / 0.737, 2,686 ms (default 1.5 s timeout: every call times out, the order is kept) | `RERANK_ENABLED=true eval:run --out eval/runs/t15-with-1500ms.json` |
| 2026-12-24 | 16 (P10) | bench, one version | 100k / 300k snippets | exact vs HNSW p95 (`psql`) | 246 / 1,565 ms | 14 / 20 ms; top-50 recall 0.016 / 0.000 on random vectors: not added, `DECISIONS.md` | `docs/spikes/retrieval-latency.md` |
| 2026-12-24 | 16 (P10) | B1 | all | hit@5 / MRR, p95 | 0.874 / 0.737, 783 ms (exact) | 0.866 / 0.729, 464 ms (HNSW; django's recall 0.997) | `eval:run --out eval/runs/t16-hnsw.json` with the index, `t16-exact.json` without |
| 2026-12-24 | 18 | B1 | all | returned lists after merging `on-demand-ingestion` 3c50500 | — | 127 / 127 equal to the run before the merge; no query embedding failed, so the full-text fallback never answered. With no embeddings server at all, `eval:run` stops at the first question whose full-text ranking is empty, as such a query returns the embedding's error | `eval:run --out eval/runs/m4-final.json`, compared per question; `EMBEDDINGS_URL=http://127.0.0.1:9/v1 eval:run` |
| 2026-12-24 | M4 review H1 | resolve fixtures of 2026-12-24: the 39 names, and the review's 10 live names recorded by `scripts/record-resolve.sh` | source | correct / wrong / none | 42 / 7 / 0 of 49; wrong: torch → /sionide21/torch (2 stars), openai → /rellfy/openai (128), pg → /fogleman/pg (210), url → /tal/url (11), selenium → /shvets/selenium (20), tensorflow → /ankane/tensorflow (382, archived), jwt → /vaccovecrana/jwt (0, Maven `io.vacco.jwt`) | 49 / 0 / 0; torch → /pytorch/pytorch, openai → /openai/openai-python, pg → /brianc/node-postgres, url → /servo/rust-url, tensorflow → /tensorflow/tensorflow (PyPI's `Download` link, now read), selenium → none (no registry names SeleniumHQ), jwt → none. Two expectations were set after the registries were read: jwt expects none, as its only repository with a clear lead, /jwt/ruby-jwt, is named only as the RubyGem's homepage, which is not read for a differently named repository, and the rest are 188 and 158 stars; and the hand-written squatter /evil/widgetry-tools has 2,900 stars, not 9,000, since a repository with 30 times the stars now wins by design | `cargo test --test eval_resolve_source -- --nocapture` |
| 2026-12-24 | M4 review H1 | same | source | correct of 49 by `ONDEMAND_MIN_STARS_SEARCH` | — | 0 and 10: 48 (selenium → /shvets/selenium); 50, 100, 200, 300: 49; 500: 48 (widgetry → /evil/widgetry-tools); 1000: 46 (markupsafe, tomli none). 100 stays | `ONDEMAND_MIN_STARS_SEARCH=<n> cargo test --test eval_resolve_source -- --nocapture` |
| 2026-12-24 | M4 review H1 | same | source | GitHub API calls per lookup | 0 for a lone repository (markupsafe), 2–4 for the others | 1 for markupsafe, as a lone repository's stars are read too; the others unchanged, the new names 2–4 | same |
| 2026-12-24 | M4 review H2 | B1 | api and howto questions (80) | code@10, new: a code snippet of an expected section among an answer's first ten | — | B1's ranking 0.775 (62 of 80); M4 final 0.500 (40 of 80): one snippet per section dropped the code of a section whose prose ranked first. Every other number of both runs equals its committed report | `eval:run --out eval/runs/fix-m4-final.json`; `eval:run --set per_section=0 --set history_weight=1.0 --set candidates=50 --out eval/runs/fix-b1.json` |
| 2026-12-24 | M4 review H2 | B1 | all | hit@5 / MRR / code@10 / history share / duplicate share / waste | 0.874 / 0.737 / 0.500 / 0.066 / 0.000 / 0.937 (one snippet per section) | 0.850 / 0.730 / 0.800 / 0.042 / 0.192 / 0.916 (a section's best code and best prose snippet); the duplicate share counts the code after its section's prose, which the collapse now keeps on purpose; no answer repeats a section's snippet of one kind | `eval:run --out eval/runs/fix-h2.json` |
| 2026-12-24 | M4 review H2 | B1 | tune | hit@5 / MRR / code@10 | 0.877 / 0.741 / 0.522 | 0.849 / 0.734 / 0.806: 15 questions' first hit moved down one to three places, as earlier sections' code took them, and none moved up; hit@5 lost markupsafe-escape-1 (5 → 6), requests-stream-1 (4 → 6) and ripgrep-types-1 (4 → 6) | same |
| 2026-12-24 | M4 review H2 | B1 | holdout | hit@5 / MRR / code@10 | 0.857 / 0.715 / 0.385 | 0.857 / 0.706 / 0.769 | same |
| 2026-12-24 | M4 review M1 | B1, no embeddings server (`EMBEDDINGS_URL=http://127.0.0.1:9/v1`) | all | answered / hit@5 / MRR / code@10 | 22 of 127 (105 end in the embedding's error, now scored as misses) / 0.094 / 0.085 / 0.037 (full text needs every word) | 127 of 127 / 0.622 / 0.447 / 0.550 (any word, best match first); tune 0.623 / 0.432, holdout 0.619 / 0.520 | `eval:run --out eval/runs/fix-m1-fallback-or.json`, and `fix-m1-fallback-and.json` with the fallback's query as before |
| 2026-12-24 | M4 review M1 | B1 | all | returned lists equal to the run before | — | 127 / 127: with a query embedding, full text still needs every word (ORing it there lowers MRR to 0.664, the review measured) | `eval:run --out eval/runs/fix-m1-normal.json`, compared per question |
| 2026-12-24 | M4 review M2 | resolve fixtures of 2026-12-24 | ranking, operator-vs-ondemand | resolve_top1 | 12/12 | 12/12; an operator library titled after another library is now listed after the one whose ID is the name, and no longer stops its lookup (`tests/retrieval.rs`, `tests/ondemand_resolve.rs`) | `cargo test --test eval_resolve_rank -- --nocapture` |
| 2026-12-24 | M4 review M3 | B1 index | the 12 corpus libraries | trust score, Source Reputation | 12 High: django 9.25, requests 9.05, ripgrep 8.98, commander.js 8.94, click 8.87, ky 8.55, chalk 8.32, itsdangerous 7.94, serde 7.94, picocolors 7.55, tomli 7.40, markupsafe 7.38 | 9 High, 3 Medium: django, requests, ripgrep 8.45, commander.js 8.22, chalk 8.04, click 8.02, ky 8.01, serde 7.54, itsdangerous 7.30, picocolors 6.92, markupsafe 6.62, tomli 6.60. The repository's age is not stored yet for these rows and counts 0.5; all twelve repositories are over three years old, so their next index adds 1.0 and makes all twelve High | `migrate`, `library:trust` |
| 2026-12-24 | M4 review M3 | the review's probe `p4` (pure) | squatter against the real library | trust score | squatter (100 bought stars, 1,000 snippets, pushed yesterday, 60 ratings of 5) 7.02 High, real (500 stars, 50 snippets, indexed a year ago, 60 ratings of 0) 4.58 Medium | squatter 3.96 Low (a 30-day-old repository), real 6.30 Medium (five years old); a 0-star registry repository with 1,000 snippets 2.85 Low (6.25 Medium before) | `cargo test --test trust` |
| 2026-12-24 | M4 review M4 | — (`tests/feedback.rs`) | the review's probe `p5`: 60 ratings of one library from 20 /64s of one IPv6 /48 | ratings recorded / networks counted | 60 / 20 (trust 3.75 Low → 4.44 Medium) | 3 / 1; a rating of an unknown library, answered before any limit, is throttled at 60 a minute | `cargo test --test feedback` |
| 2026-12-24 | M4 review M5 | B1 | holdout (21; 1 version question) | hit@5 / MRR / history share, Decision 5's version rule → the wider one (Task 9) | 0.857 / 0.706 / 0.043 | 0.857 / 0.706 / 0.055: the holdout cannot test the widening, as both rules catch its one version question (click-version-1); the wider rule only takes a third ordinary holdout question for a version question (ripgrep-encoding-1, for `UTF-16`) | `eval:run --out eval/runs/fix-m5-narrow.json` with Decision 5's rule, `fix-m5-wide.json` without |
| 2026-12-24 | M4 review M5 | B1 | tune (106; 11 version questions) | version questions caught / ordinary ones taken for version questions, and version hit@5 | 7 / 2, 0.583 | 11 / 7, 0.917: the widening catches exactly the four tune questions it was written for, and the review's 15 ordinary agent phrasings read 12 as version questions (`OAuth 2.0`, `port 8080`, `run a database migration`): real traffic keeps more history at full weight than the 0.042 history share says | same |
| 2026-12-24 | M5 Task 5 (m4 L9, L10) | B1 | all / tune / holdout | hit@5 / MRR | 0.850 / 0.730, 0.849 / 0.734, 0.857 / 0.706 (after the review) | the same: 127 of 127 returned lists equal to `eval/baseline.json`'s. No question names a language, so the language weight (now 1.15 times, was 0.02 added) moves none; and the root `conf.py` rule changes no corpus library's `.txt` roots (the only `.txt` documents are django's 679 under `docs/`, read through `docs/conf.py`), so nothing was re-indexed. `--baseline eval/baseline.json --max-drop 0.01` passes | `eval:run --baseline eval/baseline.json --max-drop 0.01 --out eval/runs/m5-task5.json` |
| 2026-12-24 | M5 Task E2 (hosted embeddings) | B1, re-embedded | all / holdout | hit@5 / MRR / code@10 | nomic-embed-text 768: 0.850 / 0.730 / 0.800; holdout 0.857 / 0.706 / 0.769 (`eval/baseline.json`) | qwen/qwen3-embedding-8b at 1024 **with nomic's prefixes** (`search_document: ` on snippets, `search_query: ` on queries; see the correction under "M5 hosted profile"), three runs on one index: all 0.913–0.929 / 0.752–0.763 / 0.887; holdout 0.952 / 0.697–0.721 / 0.846. The spike (`context9-embed-eval`, a30b894), whose "no query prefix" run had the same prefixes (correction below), had 0.937 / 0.766 / 0.887: code@10 the same, hit@5 one to three questions lower, MRR within 0.014. The runs differ from each other by up to 2 questions with nothing changed, so OpenRouter's query vectors are not deterministic; the spike's numbers sit at the top of that spread, not inside it, so `eval/baseline.json` stays nomic's. Against it `--max-drop 0.01` reports MRR falls for chalk, requests, serde and commander.js (first-place moves), as the spike saw | `library:reembed` on a copy of the eval data (12 versions, 12,698 snippets re-embedded in 9 min, about 1.65M tokens, about $0.017), then `eval:run --out …/qwen1024.json` three times |
| 2026-12-25 | M5 Task E2 correction (hosted embeddings) | B1, re-embedded | all / holdout | hit@5 / MRR / code@10 | qwen3 1024 with nomic's prefixes: 0.913–0.929 / 0.759–0.764 / 0.887 | qwen3 1024 with no prefix on either side: 0.913 / 0.753–0.760 / 0.887 (hit@3 0.835 against 0.874, hit@10 0.945 against 0.976); the first is the hosted default | `library:reembed` on a copy with the prefixes unset, `eval:run` three times each; see "Correction" under "M5 hosted profile" |
| 2026-12-25 | M5 close (Task 25) | B1 on the eval stack (nomic 768), the final tree | all / tune / holdout | hit@5 / MRR / code@10 | 0.850 / 0.730 / 0.800, 0.849 / 0.734 / 0.806, 0.857 / 0.706 / 0.769 (`eval/baseline.json`) | the same: every metric equal to the baseline's, no question failed or unindexed | `eval:run --baseline eval/baseline.json --max-drop 0.01` |
| 2026-12-25 | M5 Task 24 (HNSW gate at 1024 dimensions) | the qwen3 1024 index of B1, an expression index `((embedding::vector(1024)))` and the query ordering by it; the 113 of 127 questions whose query embedded in every run | all | hit@5 / hit@10 / MRR | exact scan, 5 runs: 0.903–0.912 / 0.938 / 0.729–0.742 | HNSW, 3 runs: 0.903–0.912 / 0.938 / 0.735–0.741: no drop beyond the spread between exact runs; top-50 recall 0.996 on django's own vectors | `docs/COSTS.md`, "HNSW at one million rows" |
| 2026-12-26 | M6 Task 8 (rendered-answer budget) | B1 | all | answer tokens mean / p95; hit@k, recall@5, MRR, code@10 | 4811 / 6311; 0.622, 0.787, 0.850, 0.945, 0.831, 0.730, 0.800 | 4311 / 4986; the same, overall, per split and per library. `--strict` exits 1 on two ratios only: history share 0.042 → 0.045 (tune 0.039 → 0.043), and duplicate share in the holdout (0.185 → 0.186) and six libraries (commander.js most, 0.152 → 0.166), while their tokens fall (history 41,056 → 37,720, duplicate 87,923 → 77,568, none up on any question): the whole answer shrank more (456,881 → 407,611 snippet tokens). Relevant tokens 38,216 → 37,745; waste 0.916 → 0.907. Stopping at the first snippet that does not fit, instead of skipping it, fails the same two ratios (history 0.045) | `scripts/eval-m6.sh --strict --baseline eval/runs/m6-before.json --out eval/runs/m6-task8.json` |
| 2026-12-26 | M6 Task 11 (a headingless snippet takes its document's or path's title) | B1, re-indexed (ripgrep, chalk, django, serde, ky, picocolors) | all | untitled snippets; hit@k, recall@5, MRR, code@10; answer tokens mean | 16; 0.622, 0.787, 0.850, 0.945, 0.831, 0.730, 0.800; 4311 | 0; the same, overall, per split and per library; 4312. `--strict` against Task 8 exits 1 on answer tokens (+77 over 22 questions, the headings now printed) and token waste (under 0.0005) only. Against `m6-before.json` it fails the same history and duplicate share ratios Task 8 did, and serde's answer tokens (1982 → 1983) | `EVAL_M6_PREPARE='<library:reindex --sync those six>' scripts/eval-m6.sh --strict --baseline eval/runs/m6-task8.json --out eval/runs/m6-task11.json` |
| 2026-12-26 | M6 Task 12 (one block per section in the text answer) | B1, re-indexed as Task 11 | all | answer tokens mean / p95; hit@k, recall@5, MRR, code@10 | 4312 / 4986; 0.622, 0.787, 0.850, 0.945, 0.831, 0.730, 0.800 | 4226 / 4994; the same, overall, per split and per library. The freed tokens take 99 more snippets (2,972 → 3,071), so `--strict` against Task 11 exits 1 on waste (0.907 → 0.910) and duplicate share (0.190 → 0.193) among others. Against `baseline.json` it exits 1 on the duplicate and history share ratios only, while every library's duplicate and history tokens are at or below the baseline's (87,923 → 81,386 and 17,507 → 17,009): the answers hold fewer tokens (456,881 → 421,725) | `EVAL_M6_PREPARE='<library:reindex --sync those six>' scripts/eval-m6.sh --strict --baseline eval/runs/m6-task11.json --out eval/runs/m6-task12.json` |
| 2026-12-27 | M7 Task 6 (AsciiDoc and RDoc readers) | scratch index, local Ollama: rake `09a299d`, spring-boot `f92bec5` | ruby/rake, spring-projects/spring-boot | snippets (code) | rake: failed, no documentation files; spring-boot: 6 (0) | rake: 148 (51) from 8 `.rdoc`; spring-boot: 1942 (596) from 227 `.adoc` and 2 `.md`. The 13 corpus libraries, re-indexed, score as before this task | `library:add <repo> --sync`; `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json` |

## Runs

### B0: the unmodified retrieval (Task 3, 2026-12-23)

Corpus B0: `eval/libraries.json` at its tags, django without its `.txt` docs (21 snippets). `eval:run --out eval/baseline.json`, 127 questions, 115 scored. The 12 django questions answered only by `.txt` files are not scored on B0; counted as misses, django's hit@5 is 3/15 = 0.200.

| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 115 | 0.617 | 0.791 | 0.878 | 0.948 | 0.857 | 0.731 | 0.892 | 0.268 | 0.175 | 416 | 1185 |
| split holdout | 20 | 0.650 | 0.750 | 0.850 | 0.900 | 0.825 | 0.729 | 0.892 | 0.307 | 0.195 | 446 | 1010 |
| split tune | 95 | 0.611 | 0.800 | 0.884 | 0.958 | 0.863 | 0.731 | 0.892 | 0.259 | 0.171 | 414 | 1185 |
| kind api | 30 | 0.667 | 0.867 | 0.933 | 1.000 | 0.917 | 0.786 | 0.898 | 0.282 | 0.177 | 397 | 998 |
| kind concept | 19 | 0.684 | 0.789 | 0.947 | 0.947 | 0.921 | 0.776 | 0.896 | 0.243 | 0.096 | 433 | 1237 |
| kind howto | 43 | 0.605 | 0.767 | 0.860 | 0.930 | 0.826 | 0.709 | 0.874 | 0.301 | 0.186 | 422 | 1303 |
| kind troubleshoot | 13 | 0.462 | 0.615 | 0.692 | 0.923 | 0.692 | 0.589 | 0.901 | 0.245 | 0.215 | 425 | 685 |
| kind version | 10 | 0.600 | 0.900 | 0.900 | 0.900 | 0.900 | 0.756 | 0.941 | 0.133 | 0.000 | 312 | 687 |
| /alexeyraspopov/picocolors | 9 | 0.667 | 0.778 | 0.889 | 0.889 | 0.889 | 0.731 | 0.833 | 0.512 | 0.244 | 588 | 1237 |
| /burntsushi/ripgrep | 11 | 0.455 | 0.636 | 0.727 | 0.818 | 0.727 | 0.578 | 0.874 | 0.387 | 0.159 | 242 | 1010 |
| /chalk/chalk | 10 | 0.700 | 0.800 | 0.900 | 1.000 | 0.900 | 0.792 | 0.918 | 0.126 | 0.000 | 392 | 1973 |
| /django/django | 3 | 0.667 | 1.000 | 1.000 | 1.000 | 1.000 | 0.778 | 0.845 | 0.102 | 0.000 | 1039 | 1185 |
| /hukkin/tomli | 9 | 0.556 | 0.889 | 1.000 | 1.000 | 1.000 | 0.744 | 0.949 | 0.140 | 0.250 | 427 | 687 |
| /pallets/click | 12 | 0.417 | 0.583 | 0.750 | 0.833 | 0.750 | 0.541 | 0.921 | 0.186 | 0.287 | 512 | 1499 |
| /pallets/itsdangerous | 10 | 0.300 | 0.900 | 0.900 | 1.000 | 0.900 | 0.610 | 0.918 | 0.230 | 0.232 | 509 | 1044 |
| /pallets/markupsafe | 9 | 0.556 | 0.778 | 0.889 | 1.000 | 0.833 | 0.705 | 0.894 | 0.208 | 0.416 | 328 | 527 |
| /psf/requests | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.864 | 0.811 | 0.864 | 0.280 | 0.220 | 320 | 537 |
| /serde-rs/serde | 9 | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 0.856 | 0.115 | 0.000 | 431 | 1303 |
| /sindresorhus/ky | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.909 | 0.806 | 0.864 | 0.370 | 0.000 | 486 | 1151 |
| /tj/commander.js | 11 | 0.818 | 0.818 | 0.909 | 0.909 | 0.864 | 0.846 | 0.910 | 0.300 | 0.288 | 548 | 1303 |

Not scored, nothing expected is indexed: django-relations-1, django-race-1, django-atomic-1, django-datamigration-1, django-customuser-1, django-signals-1, django-cache-1, django-selectrelated-1, django-csrf-1, django-appregistry-1, django-release-1, django-release-2

### B1: django's `.txt` docs indexed (Task 6, 2026-12-23)

Corpus B1: B0 with django re-indexed by Task 6 (10,453 snippets). `eval:run --out eval/runs/t6.json`, now `eval/baseline.json`; 127 questions, all scored. `django-release-1` expected a `What's new` section, which has no snippet of its own (its text is in the subsections), so it now expects `Background Tasks`, the feature the question names. Latency is noisier than B0's: another stack and another eval job ran beside it (django's p95 is one 6.5 s question).

| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 127 | 0.598 | 0.764 | 0.850 | 0.913 | 0.831 | 0.708 | 0.899 | 0.247 | 0.164 | 466 | 1334 |
| split holdout | 21 | 0.619 | 0.714 | 0.857 | 0.905 | 0.833 | 0.703 | 0.893 | 0.289 | 0.184 | 367 | 1042 |
| split tune | 106 | 0.594 | 0.774 | 0.849 | 0.915 | 0.830 | 0.709 | 0.900 | 0.239 | 0.160 | 505 | 1334 |
| kind api | 32 | 0.625 | 0.812 | 0.875 | 0.938 | 0.859 | 0.737 | 0.906 | 0.272 | 0.167 | 319 | 1187 |
| kind concept | 19 | 0.684 | 0.789 | 0.947 | 0.947 | 0.921 | 0.776 | 0.910 | 0.210 | 0.090 | 445 | 1379 |
| kind howto | 48 | 0.583 | 0.708 | 0.812 | 0.875 | 0.781 | 0.675 | 0.882 | 0.280 | 0.169 | 447 | 1623 |
| kind troubleshoot | 16 | 0.438 | 0.688 | 0.750 | 0.938 | 0.750 | 0.604 | 0.897 | 0.223 | 0.208 | 619 | 1182 |
| kind version | 12 | 0.667 | 0.917 | 0.917 | 0.917 | 0.917 | 0.797 | 0.943 | 0.118 | 0.000 | 628 | 956 |
| /alexeyraspopov/picocolors | 9 | 0.667 | 0.778 | 0.889 | 0.889 | 0.889 | 0.731 | 0.833 | 0.512 | 0.244 | 371 | 775 |
| /burntsushi/ripgrep | 11 | 0.455 | 0.636 | 0.727 | 0.818 | 0.727 | 0.578 | 0.874 | 0.387 | 0.159 | 232 | 1020 |
| /chalk/chalk | 10 | 0.700 | 0.800 | 0.900 | 1.000 | 0.900 | 0.792 | 0.918 | 0.126 | 0.000 | 647 | 1096 |
| /django/django | 15 | 0.467 | 0.600 | 0.667 | 0.667 | 0.667 | 0.551 | 0.935 | 0.125 | 0.085 | 642 | 6466 |
| /hukkin/tomli | 9 | 0.556 | 0.889 | 1.000 | 1.000 | 1.000 | 0.744 | 0.949 | 0.140 | 0.250 | 690 | 1437 |
| /pallets/click | 12 | 0.417 | 0.583 | 0.750 | 0.833 | 0.750 | 0.541 | 0.921 | 0.186 | 0.287 | 433 | 1623 |
| /pallets/itsdangerous | 10 | 0.300 | 0.900 | 0.900 | 1.000 | 0.900 | 0.610 | 0.918 | 0.230 | 0.232 | 534 | 717 |
| /pallets/markupsafe | 9 | 0.556 | 0.778 | 0.889 | 1.000 | 0.833 | 0.705 | 0.894 | 0.208 | 0.416 | 447 | 1112 |
| /psf/requests | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.864 | 0.811 | 0.864 | 0.280 | 0.220 | 578 | 1809 |
| /serde-rs/serde | 9 | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 0.856 | 0.115 | 0.000 | 288 | 766 |
| /sindresorhus/ky | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.909 | 0.806 | 0.864 | 0.370 | 0.000 | 291 | 1269 |
| /tj/commander.js | 11 | 0.818 | 0.818 | 0.909 | 0.909 | 0.864 | 0.846 | 0.910 | 0.300 | 0.288 | 770 | 1063 |

### Task 8: snippets per section (2026-12-23)

`scripts/eval-sweep.sh per_section 0 1 2` on B1 (0 is B1's ranking). 1 has the best MRR on both splits and no duplicates; 2 keeps a sixth of the tokens in repeats and gains no hit@5, so the default is 1. A section's code and prose snippets now count as one: when the prose ranks first, the code block is not in the answer (its own snippet carries the prose as its description, so the other way round loses nothing). Latency in these runs is not comparable: an enrichment re-index and the HNSW bench ran beside them.

| per_section | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 0.849 | 0.709 | 0.9 | 0.239 | 0.16 | 2487 | 0.857 | 0.703 | 0.893 | 0.289 | 0.184 | 2198 | 0.917 |
| 1 | 0.877 | 0.72 | 0.934 | 0 | 0.216 | 2091 | 0.857 | 0.713 | 0.947 | 0 | 0.203 | 1310 | 0.917 |
| 2 | 0.849 | 0.712 | 0.916 | 0.162 | 0.181 | 1471 | 0.857 | 0.704 | 0.925 | 0.176 | 0.196 | 1445 | 0.917 |

### Task 9: the weight of release history (2026-12-23)

`scripts/eval-sweep.sh history_weight 1.0 0.7 0.5 0.3 0.1` from the Task 8 state. With the version-question rule of Decision 5, every weight below 1 loses 4 of the 12 version questions, which the rule does not see ("Which release of picocolors…", "When was soft_unicode removed…", "calendar versioning", "Commander 15 is ESM only"):

| history_weight | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1.0 | 0.877 | 0.72 | 0.934 | 0 | 0.216 | 1515 | 0.857 | 0.713 | 0.947 | 0 | 0.203 | 1390 | 0.917 |
| 0.7 | 0.84 | 0.713 | 0.934 | 0 | 0.16 | 1105 | 0.857 | 0.715 | 0.947 | 0 | 0.158 | 935 | 0.583 |
| 0.5 | 0.84 | 0.717 | 0.934 | 0 | 0.143 | 1878 | 0.857 | 0.715 | 0.947 | 0 | 0.156 | 857 | 0.583 |
| 0.3 | 0.84 | 0.717 | 0.934 | 0 | 0.13 | 1321 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1228 | 0.583 |
| 0.1 | 0.84 | 0.717 | 0.934 | 0 | 0.129 | 1108 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 929 | 0.583 |

The rule is therefore wider than Decision 5: any word starting `releas`, `version` or `removed`, and any number, makes a version question too. Taking an ordinary question for a version question only leaves history at its full score (10 of the 115 others read as version questions, 4 of them under Decision 5 already and 6 only for a number, as `403` or `UTF-16`), while missing a version question weighs its answer down. With it:

| history_weight | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1.0 | 0.877 | 0.72 | 0.934 | 0 | 0.216 | 1494 | 0.857 | 0.713 | 0.947 | 0 | 0.203 | 1819 | 0.917 |
| 0.7 | 0.877 | 0.737 | 0.934 | 0 | 0.162 | 1761 | 0.857 | 0.715 | 0.947 | 0 | 0.158 | 933 | 0.917 |
| 0.5 | 0.877 | 0.741 | 0.934 | 0 | 0.146 | 1387 | 0.857 | 0.715 | 0.947 | 0 | 0.156 | 1538 | 0.917 |
| 0.3 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 2308 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1838 | 0.917 |
| 0.1 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 1456 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1602 | 0.917 |

0.3 and 0.1 are within 0.001 of each other; 0.3 is the default, the gentler on a version question the rule still misses.

### Task 13: the tuning sweep (2026-12-23)

`scripts/eval-sweep.sh` for each knob from the Task 9 state (`per_section=1`, `history_weight=0.3`), the others at their defaults. Latency is not comparable between rows: other jobs (an enrichment re-index, the HNSW bench) ran beside the sweep.

- `rrf_k`: hit@5 and MRR do not move from 10 to 100; 60 stays.
- `fts_weight`: 1 is best on tune; 0.5 loses 0.023 holdout MRR.
- `language_boost`: no effect, as no eval question names a language; 0.02 stays.
- `title_boost`: every value hurts tune MRR (0.741 to 0.591 at 0.005) while it raises holdout hit@5 (0.857 to 0.905): a title that is the library's name ("MarkupSafe", "picocolors") holds a word of every question about that library, so the boost lifts the overview. Not taken, as it loses on tune; 0 stays.
- `candidates`: equal hit@5 and MRR at 30, 50 and 100; 100 halves the history share (0.133 to 0.062), since more documentation sections reach the answer before history does. Taken on that tie-break.

The combination is `candidates=100` alone, run as `eval/runs/t13.json` (the row above).
| rrf_k | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 10 | 0.877 | 0.741 | 0.934 | 0 | 0.151 | 1325 | 0.857 | 0.715 | 0.947 | 0 | 0.144 | 1100 | 0.917 |
| 30 | 0.877 | 0.741 | 0.934 | 0 | 0.137 | 2019 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1790 | 0.917 |
| 60 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 1877 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1537 | 0.917 |
| 100 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 2268 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1503 | 0.917 |

| fts_weight | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0.5 | 0.877 | 0.737 | 0.934 | 0 | 0.134 | 1672 | 0.857 | 0.692 | 0.947 | 0 | 0.136 | 1730 | 0.917 |
| 1 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 1062 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 973 | 0.917 |
| 1.5 | 0.877 | 0.737 | 0.934 | 0 | 0.138 | 1336 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 1364 | 0.917 |
| 2 | 0.877 | 0.737 | 0.934 | 0 | 0.145 | 101 | 0.857 | 0.715 | 0.947 | 0 | 0.156 | 67 | 0.917 |

| language_boost | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 102 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 101 | 0.917 |
| 0.01 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 87 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 80 | 0.917 |
| 0.02 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 102 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 70 | 0.917 |
| 0.05 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 113 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 77 | 0.917 |

| title_boost | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 498 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 937 | 0.917 |
| 0.005 | 0.877 | 0.591 | 0.934 | 0 | 0.133 | 906 | 0.905 | 0.652 | 0.947 | 0 | 0.147 | 942 | 0.917 |
| 0.01 | 0.821 | 0.571 | 0.934 | 0 | 0.133 | 1247 | 0.905 | 0.603 | 0.947 | 0 | 0.151 | 798 | 0.833 |
| 0.02 | 0.792 | 0.53 | 0.934 | 0 | 0.134 | 1025 | 0.857 | 0.559 | 0.947 | 0 | 0.151 | 1074 | 0.833 |

| candidates | tune hit@5 | MRR | waste | dup | hist | p95 ms | holdout hit@5 | MRR | waste | dup | hist | p95 ms | version hit@5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 30 | 0.877 | 0.741 | 0.92 | 0 | 0.161 | 1186 | 0.857 | 0.715 | 0.935 | 0 | 0.16 | 1460 | 0.917 |
| 50 | 0.877 | 0.741 | 0.934 | 0 | 0.133 | 1083 | 0.857 | 0.715 | 0.947 | 0 | 0.136 | 842 | 0.917 |
| 100 | 0.877 | 0.741 | 0.934 | 0 | 0.062 | 1059 | 0.857 | 0.715 | 0.951 | 0 | 0.086 | 1193 | 0.917 |

### M4 final (Task 18, 2026-12-24)

Corpus B1, M4's defaults, on the merge of `on-demand-ingestion` at 3c50500: `eval:run --out eval/runs/m4-final.json --baseline eval/baseline.json --max-drop 0.0` against B1 exits 0; the report is now `eval/baseline.json`.

| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 127 | 0.622 | 0.787 | 0.874 | 0.945 | 0.850 | 0.737 | 0.937 | 0.000 | 0.066 | 116 | 521 |
| split holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.715 | 0.951 | 0.000 | 0.086 | 112 | 407 |
| split tune | 106 | 0.623 | 0.802 | 0.877 | 0.943 | 0.854 | 0.741 | 0.934 | 0.000 | 0.062 | 118 | 521 |
| kind api | 32 | 0.656 | 0.844 | 0.906 | 0.938 | 0.891 | 0.769 | 0.952 | 0.000 | 0.055 | 115 | 759 |
| kind concept | 19 | 0.684 | 0.789 | 0.947 | 1.000 | 0.921 | 0.785 | 0.917 | 0.000 | 0.091 | 118 | 363 |
| kind howto | 48 | 0.625 | 0.729 | 0.854 | 0.917 | 0.812 | 0.718 | 0.931 | 0.000 | 0.059 | 112 | 279 |
| kind troubleshoot | 16 | 0.438 | 0.750 | 0.750 | 1.000 | 0.750 | 0.629 | 0.941 | 0.000 | 0.082 | 125 | 746 |
| kind version | 12 | 0.667 | 0.917 | 0.917 | 0.917 | 0.917 | 0.797 | 0.941 | 0.000 | 0.000 | 120 | 390 |
| /alexeyraspopov/picocolors | 9 | 0.667 | 0.778 | 0.889 | 1.000 | 0.889 | 0.769 | 0.928 | 0.000 | 0.528 | 118 | 390 |
| /burntsushi/ripgrep | 11 | 0.455 | 0.636 | 0.818 | 1.000 | 0.818 | 0.621 | 0.923 | 0.000 | 0.052 | 120 | 160 |
| /chalk/chalk | 10 | 0.700 | 0.800 | 0.900 | 1.000 | 0.900 | 0.792 | 0.950 | 0.000 | 0.000 | 118 | 759 |
| /django/django | 15 | 0.467 | 0.600 | 0.667 | 0.667 | 0.667 | 0.552 | 0.941 | 0.000 | 0.023 | 126 | 185 |
| /hukkin/tomli | 9 | 0.556 | 1.000 | 1.000 | 1.000 | 1.000 | 0.778 | 0.962 | 0.000 | 0.215 | 164 | 521 |
| /pallets/click | 12 | 0.500 | 0.583 | 0.750 | 0.833 | 0.750 | 0.602 | 0.959 | 0.000 | 0.000 | 108 | 407 |
| /pallets/itsdangerous | 10 | 0.400 | 0.900 | 0.900 | 1.000 | 0.900 | 0.664 | 0.949 | 0.000 | 0.191 | 108 | 126 |
| /pallets/markupsafe | 9 | 0.556 | 0.778 | 1.000 | 1.000 | 0.944 | 0.711 | 0.919 | 0.000 | 0.553 | 112 | 172 |
| /psf/requests | 11 | 0.727 | 0.909 | 1.000 | 1.000 | 0.909 | 0.841 | 0.933 | 0.000 | 0.001 | 112 | 707 |
| /serde-rs/serde | 9 | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 0.876 | 0.000 | 0.000 | 145 | 530 |
| /sindresorhus/ky | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.909 | 0.807 | 0.926 | 0.000 | 0.000 | 130 | 765 |
| /tj/commander.js | 11 | 0.909 | 0.909 | 0.909 | 1.000 | 0.864 | 0.922 | 0.932 | 0.000 | 0.030 | 85 | 123 |

### After the M4 review (2026-12-24)

Corpus B1, the defaults after the review's fixes: `eval:run --out eval/runs/fix-final.json`, now `eval/baseline.json`. `--baseline eval/runs/fix-b1.json --max-drop 0.0` passes; against M4 final it reports the falls the Changes rows explain (hit@5 overall and of ripgrep, markupsafe and requests, and the MRR of nine libraries by 0.001 to 0.029).

| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 127 | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 0.916 | 0.192 | 0.042 | 34 | 50 |
| split holdout | 21 | 0.619 | 0.714 | 0.857 | 0.952 | 0.833 | 0.706 | 0.769 | 0.928 | 0.185 | 0.055 | 34 | 40 |
| split tune | 106 | 0.623 | 0.802 | 0.849 | 0.943 | 0.830 | 0.734 | 0.806 | 0.914 | 0.194 | 0.039 | 33 | 50 |
| kind api | 32 | 0.656 | 0.844 | 0.875 | 0.938 | 0.859 | 0.762 | 0.844 | 0.931 | 0.231 | 0.039 | 32 | 50 |
| kind concept | 19 | 0.684 | 0.789 | 0.947 | 1.000 | 0.921 | 0.780 | 0.000 | 0.912 | 0.131 | 0.063 | 29 | 45 |
| kind howto | 48 | 0.625 | 0.729 | 0.812 | 0.917 | 0.781 | 0.706 | 0.771 | 0.902 | 0.220 | 0.039 | 34 | 50 |
| kind troubleshoot | 16 | 0.438 | 0.750 | 0.750 | 1.000 | 0.750 | 0.626 | 0.000 | 0.920 | 0.188 | 0.038 | 37 | 58 |
| kind version | 12 | 0.667 | 0.917 | 0.917 | 0.917 | 0.917 | 0.797 | 0.000 | 0.940 | 0.038 | 0.000 | 31 | 47 |
| /alexeyraspopov/picocolors | 9 | 0.667 | 0.778 | 0.889 | 1.000 | 0.889 | 0.740 | 1.000 | 0.865 | 0.271 | 0.363 | 29 | 38 |
| /burntsushi/ripgrep | 11 | 0.455 | 0.636 | 0.727 | 1.000 | 0.727 | 0.596 | 0.857 | 0.895 | 0.278 | 0.017 | 35 | 41 |
| /chalk/chalk | 10 | 0.700 | 0.800 | 0.900 | 1.000 | 0.900 | 0.792 | 0.667 | 0.941 | 0.051 | 0.000 | 32 | 37 |
| /django/django | 15 | 0.467 | 0.600 | 0.667 | 0.667 | 0.667 | 0.551 | 0.250 | 0.936 | 0.107 | 0.019 | 49 | 58 |
| /hukkin/tomli | 9 | 0.556 | 1.000 | 1.000 | 1.000 | 1.000 | 0.778 | 1.000 | 0.954 | 0.109 | 0.116 | 34 | 39 |
| /pallets/click | 12 | 0.500 | 0.583 | 0.750 | 0.833 | 0.750 | 0.598 | 0.600 | 0.937 | 0.196 | 0.000 | 34 | 40 |
| /pallets/itsdangerous | 10 | 0.400 | 0.900 | 0.900 | 1.000 | 0.900 | 0.662 | 1.000 | 0.930 | 0.251 | 0.048 | 32 | 40 |
| /pallets/markupsafe | 9 | 0.556 | 0.778 | 0.889 | 1.000 | 0.833 | 0.707 | 1.000 | 0.900 | 0.120 | 0.466 | 31 | 37 |
| /psf/requests | 11 | 0.727 | 0.909 | 0.909 | 1.000 | 0.864 | 0.818 | 1.000 | 0.896 | 0.325 | 0.001 | 34 | 38 |
| /serde-rs/serde | 9 | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 1.000 | 0.875 | 0.016 | 0.000 | 32 | 36 |
| /sindresorhus/ky | 11 | 0.727 | 0.818 | 0.909 | 1.000 | 0.909 | 0.806 | 1.000 | 0.899 | 0.271 | 0.000 | 33 | 36 |
| /tj/commander.js | 11 | 0.909 | 0.909 | 0.909 | 1.000 | 0.864 | 0.919 | 0.667 | 0.910 | 0.152 | 0.030 | 34 | 40 |

### M5 hosted profile: qwen3-embedding-8b at 1024 (Task E2, 2026-12-24)

Corpus B1 re-embedded through the switch procedure in `docs/QUICKSTART.md` ("Switching the embedding model"): `migrate` under the nomic settings labelled the 12 versions `nomic-embed-text`, then under `EMBEDDINGS_URL=https://openrouter.ai/api/v1`, `EMBEDDINGS_MODEL=qwen/qwen3-embedding-8b`, `EMBEDDINGS_DIMENSIONS=1024`, `EMBEDDINGS_REQUEST_DIMENSIONS=1024`, `EMBEDDINGS_DOCUMENT_PREFIX=` and `EMBEDDINGS_QUERY_PREFIX=` set empty (which did **not** mean no prefix; see the correction below) and `EMBEDDINGS_QUERY_TIMEOUT_SECONDS=5`, `library:reembed` queued the 12 versions and one worker re-embedded all 12,698 served snippets at 1024 in 9 minutes; a second `library:reembed` queued none. Three `eval:run`s on that index, no failed query (no full-text fallback):

| run | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 0.630 | 0.866 | 0.913 | 0.976 | 0.886 | 0.752 | 0.887 | 383 | 1357 |
| 2 | 0.646 | 0.866 | 0.929 | 0.976 | 0.898 | 0.763 | 0.887 | 326 | 1053 |
| 3 | 0.630 | 0.874 | 0.913 | 0.976 | 0.886 | 0.756 | 0.887 | 275 | 841 |
| nomic 768 (`eval/baseline.json`) | 0.622 | 0.787 | 0.850 | 0.945 | 0.831 | 0.730 | 0.800 | 34 | 50 |
| spike, qwen 1024, "no query prefix" (nomic's prefixes, see below) | 0.654 | 0.866 | 0.937 | 0.976 | 0.906 | 0.766 | 0.887 | 329 | 1252 |

Run 2 by group:

| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| all | 127 | 0.646 | 0.866 | 0.929 | 0.976 | 0.898 | 0.763 | 0.887 | 0.904 | 0.210 | 0.045 | 326 | 1053 |
| split holdout | 21 | 0.571 | 0.810 | 0.952 | 1.000 | 0.929 | 0.721 | 0.846 | 0.912 | 0.175 | 0.086 | 251 | 779 |
| split tune | 106 | 0.660 | 0.877 | 0.925 | 0.972 | 0.892 | 0.771 | 0.896 | 0.903 | 0.216 | 0.037 | 327 | 1232 |
| kind api | 32 | 0.656 | 0.906 | 0.906 | 0.969 | 0.875 | 0.780 | 0.906 | 0.913 | 0.225 | 0.036 | 353 | 2106 |
| kind concept | 19 | 0.526 | 0.789 | 0.895 | 1.000 | 0.895 | 0.688 | 0.000 | 0.910 | 0.137 | 0.054 | 426 | 1315 |
| kind howto | 48 | 0.688 | 0.854 | 0.938 | 0.958 | 0.885 | 0.780 | 0.875 | 0.897 | 0.247 | 0.039 | 276 | 955 |
| kind troubleshoot | 16 | 0.750 | 0.938 | 0.938 | 1.000 | 0.906 | 0.830 | 0.000 | 0.887 | 0.227 | 0.071 | 292 | 779 |
| kind version | 12 | 0.500 | 0.833 | 1.000 | 1.000 | 1.000 | 0.676 | 0.000 | 0.931 | 0.057 | 0.000 | 234 | 1232 |
| /alexeyraspopov/picocolors | 9 | 0.667 | 0.889 | 0.889 | 1.000 | 0.889 | 0.773 | 1.000 | 0.860 | 0.243 | 0.373 | 291 | 2106 |
| /burntsushi/ripgrep | 11 | 0.636 | 0.727 | 1.000 | 1.000 | 1.000 | 0.726 | 1.000 | 0.886 | 0.225 | 0.064 | 298 | 453 |
| /chalk/chalk | 10 | 0.600 | 1.000 | 1.000 | 1.000 | 0.950 | 0.767 | 0.667 | 0.935 | 0.053 | 0.000 | 327 | 1012 |
| /django/django | 15 | 0.533 | 0.667 | 0.667 | 0.800 | 0.667 | 0.594 | 0.500 | 0.921 | 0.165 | 0.016 | 556 | 889 |
| /hukkin/tomli | 9 | 0.778 | 1.000 | 1.000 | 1.000 | 1.000 | 0.889 | 1.000 | 0.948 | 0.174 | 0.067 | 459 | 1315 |
| /pallets/click | 12 | 0.583 | 0.750 | 0.917 | 1.000 | 0.875 | 0.704 | 0.900 | 0.935 | 0.191 | 0.000 | 285 | 1038 |
| /pallets/itsdangerous | 10 | 0.700 | 1.000 | 1.000 | 1.000 | 1.000 | 0.833 | 1.000 | 0.925 | 0.299 | 0.055 | 407 | 1310 |
| /pallets/markupsafe | 9 | 0.667 | 0.778 | 0.889 | 1.000 | 0.833 | 0.744 | 1.000 | 0.899 | 0.159 | 0.439 | 230 | 2774 |
| /psf/requests | 11 | 0.636 | 0.909 | 1.000 | 1.000 | 0.909 | 0.791 | 1.000 | 0.862 | 0.339 | 0.000 | 271 | 1021 |
| /serde-rs/serde | 9 | 0.667 | 1.000 | 1.000 | 1.000 | 0.944 | 0.833 | 1.000 | 0.876 | 0.019 | 0.000 | 269 | 605 |
| /sindresorhus/ky | 11 | 0.818 | 0.909 | 1.000 | 1.000 | 0.955 | 0.871 | 1.000 | 0.875 | 0.288 | 0.000 | 265 | 719 |
| /tj/commander.js | 11 | 0.545 | 0.909 | 0.909 | 1.000 | 0.864 | 0.737 | 0.778 | 0.895 | 0.231 | 0.022 | 353 | 971 |

#### Correction: what the "no prefix" runs really used, and the two settings measured (2026-12-25)

laravel-rust 0.5 reads an empty environment variable as unset (`Env::get`), so `EMBEDDINGS_DOCUMENT_PREFIX=` and `EMBEDDINGS_QUERY_PREFIX=` fell back to the defaults, nomic's `search_document: ` and `search_query: `. The E2 runs above, and the spike's `run-candidate.sh` (which passed the prefixes as empty variables), therefore embedded qwen3 snippets and queries **with nomic's prefixes**, not without any. Checked on the E2 index with no API call: of 2,000 stored snippets, 2,000 have `embed_hash = sha256("qwen/qwen3-embedding-8b@1024\0search_document: " + text)` and none have the hash without the prefix. The spike's "Instruct prefix" run, which set only the query prefix, kept `search_document: ` on its documents too.

From this commit the prefix defaults apply only while the model is a nomic one (`src/config/embeddings.rs`), so another model gets none unless its prefixes are set, and an empty value is no longer ambiguous. Both settings were then measured, each on the full eval (127 questions, no query fell back to full text), three runs each. The first re-uses the E2 index (queries re-embedded with `search_query: `); the second is a copy of it re-embedded with no prefix on either side (`library:reembed` on the copy, 12,698 snippets, about 1.65M tokens, the E2 cost):

| setting | run | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | holdout hit@5 / MRR / code@10 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| with nomic's prefixes (explicit) | 1 | 0.638 | 0.874 | 0.913 | 0.976 | 0.886 | 0.759 | 0.887 | 0.952 / 0.701 / 0.846 |
| | 2 | 0.646 | 0.874 | 0.921 | 0.976 | 0.894 | 0.764 | 0.887 | 0.952 / 0.701 / 0.846 |
| | 3 | 0.638 | 0.874 | 0.929 | 0.976 | 0.898 | 0.759 | 0.887 | 0.952 / 0.701 / 0.846 |
| none, on both sides | 1 | 0.654 | 0.835 | 0.913 | 0.945 | 0.886 | 0.760 | 0.887 | 0.952 / 0.724 / 0.923 |
| | 2 | 0.646 | 0.835 | 0.913 | 0.945 | 0.882 | 0.753 | 0.887 | 0.952 / 0.716 / 0.923 |
| | 3 | 0.654 | 0.835 | 0.913 | 0.945 | 0.882 | 0.758 | 0.887 | 0.952 / 0.724 / 0.923 |

The two are a near tie on hit@1, hit@5, MRR and code@10 (differences of at most one question, inside the run-to-run spread). The prefixes win on hit@3 (0.874 against 0.835, five questions) and hit@10 (0.976 against 0.945, four questions) and on recall@5 by a hair; no prefix is ahead on the 21-question holdout's MRR and code@10 (0.716-0.724 against 0.701; 0.923 against 0.846). **The hosted default is nomic's prefixes, set explicitly** in `deploy/cloud.env.example`: it is the setting the E2 index, the spike's numbers and the first table already measured, it is ahead on the full set's tail (hit@3, hit@10), and it needs no re-embed of anything built so far. It is not a strong result: with 127 questions one question is 0.8 points. The prefix is not part of the embedding space (`model@dimensions`), so changing it later needs the stale-space procedure of "Switching the embedding model", or old vectors stay in use.

Cost of the two sets of runs: the prefix runs re-embedded 381 queries (3 × 127), a few tens of thousands of tokens, under $0.001; the no-prefix runs embedded the corpus again, about $0.017 (the E2 figure, a little less for the missing prefix tokens), plus 381 queries; about $0.018 in all, estimated from the E2 token count and OpenRouter's rate, as the key's balance was not read. `eval/baseline.json` stays nomic's.
| 2026-12-26 | M6 Task 13 (a versioned doc folder is an older version) | B1 and zod v4.6.7 | zod, 7 Zod 4 questions | hit@5 / MRR | 0.571 / 0.351 (`INGEST_VERSIONED_FOLDERS=false`) | 0.714 / 0.398; the 3 `version=v3` questions 0.667 / 0.500 both ways, and the 127 other questions equal Task 12's | `scripts/eval-m6.sh`, see "Task 13: versioned doc folders" |
| 2026-12-26 | M6 Task 14 (a docs site beside thin repository docs) | B1 and zod v4.6.7 | serde, 9 questions | hit@5 / MRR | 0.889 / 0.903 (no `docsUrl`, the corpus default) | 0.778 / 0.632 with https://serde.rs/; the other 128 questions unchanged | `scripts/eval-m6.sh`, see "Task 14: a docs site" |
| 2026-12-27 | M7 Task 2 (one path classifier; release history also by changelog-like stems and fragment folders) | `eval/runs/m7-before.json` | all 152 | every metric | hit@5 0.836, MRR 0.706, hist 0.042 | the same, every group | `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json`, exit 0 |
| 2026-12-27 | M7 Task 3 (translated pages, test fixtures and generated files leave the index), all libraries re-indexed | `eval/runs/m7-before.json` | all 152 | hit@5 / MRR / code@10 / dup / hist / answer tok | 0.836 / 0.706 / 0.775 / 0.177 / 0.042 / 4299 | 0.836 / 0.706 / 0.798 / 0.183 / 0.042 / 4322. No hit or recall metric drops; `--strict` exits 1 on the duplicate share and answer tokens (commander.js lost its 4 zh-CN pages, and English pages take their places: dup 0.163 to 0.238), inside the limits of 0.195 and 0.046. fastapi at `0ec2409`, parsed and not embedded: 1,749 documents / 20,637 snippets to 174 / 2,598 (1,554 translated and 21 test or generated files left out) | `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json` |
| 2026-12-27 | M7 classifier fixes (fewer codes and file suffixes read as languages; `docs/build/` and listed `folders` kept), all libraries re-indexed | the Task 3 row | all 152 | hit@5 / MRR / code@10 / dup / hist / answer tok | 0.836 / 0.706 / 0.798 / 0.183 / 0.042 / 4322 | the same | `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json`, with every library re-indexed (`EVAL_M7_PREPARE`) |
| 2026-12-27 | M7 Task 4 (release history capped to `INGEST_HISTORY_SNIPPETS`=40; the three newest `releases/X.Y` notes kept whole), all libraries re-indexed | the Task 3 row | all 152; version-upgrade 15 | hit@5 / MRR / code@10 / waste / dup / hist / answer tok; version-upgrade hit@5 / MRR | 0.836 / 0.706 / 0.798 / 0.912 / 0.183 / 0.042 / 4322; 0.800 / 0.693 | 0.836 / 0.707 / 0.798 / 0.912 (0.9121 against 0.9118 in m7-before) / 0.183 / 0.038 / 4336; 0.800 / 0.694. `--strict` exits 1 on waste (+0.0003), duplicate share and answer tokens (django returns longer sections where old release notes were). History snippets: django 2,857 to 152 (library 7,744), requests 150 to 40, commander.js 172 to 40, ripgrep 61 to 40, click 59 to 40. A plain 40 dropped `releases/5.2.txt` and `6.0.txt`, which three questions expect | `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json`, with every library re-indexed (`EVAL_M7_PREPARE`) |
| 2026-12-27 | M7 Task 5 (past the files or bytes cap the best files are indexed), all libraries re-indexed | the Task 4 row | all 152 | hit@5 / MRR / code@10 / waste / dup / hist / answer tok | 0.836 / 0.707 / 0.798 / 0.912 / 0.183 / 0.038 / 4336 | the same, as no corpus library is past a cap | `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json` with every library re-indexed; `--strict` exits 1 on the same lines as Task 4 |
| 2026-12-27 | M7 Task 8 (a cancelled ranking retries as full text; the vector ranking reads each vector once) | `eval/runs/m7-before.json`, the same dump | all 152 | every metric and every returned list | hit@5 0.836, MRR 0.706 | the same, each question's returned list equal | `scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json`, exit 0 |
| 2026-12-27 | M7 close (the finished branch at `1b63e3d`, every corpus library re-indexed) | `eval/runs/m7-before.json` | all 152; version-upgrade 15 | every metric | below | `eval/runs/m7-final.json`, "M7 close" below |

### Task 14: a docs site (2026-12-26)

A thin repository's declared docs site is indexed beside its docs ([`../m6/DOCS-SITE.md`](../m6/DOCS-SITE.md)). No corpus library declares one, so the corpus measures pure-repository behaviour. 7 of the 13 are thin by the defaults (fewer than 8 doc files besides README and examples, or under 60,000 bytes of them): picocolors, chalk, tomli, itsdangerous, markupsafe, serde, ky.

`eval:run --strict`, 137 questions:

- **Site code in, no `docsUrl`**, against the code before it (759043d) on the same database: exit 0, every returned list equal.
- Against `m6-task13.json`: exit 1, on ripgrep's duplicate share (0.272 to 0.283) and answer tokens (+1), from one question's lower ranks. The code before Task 14 gives the same on this database, so it is the database and Docker engine since Task 13, not this change. The other shares reported worse differ past the fourth decimal.
- **serde with https://serde.rs/** (15 snippets to 166): the other 12 libraries are equal; serde's numbers drop.

| serde, 9 questions | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | answer tok |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| repository only | 0.889 | 0.889 | 0.889 | 1.000 | 0.778 | 0.903 | 1.000 | 0.875 | 0.016 | 1932 |
| with the site | 0.556 | 0.667 | 0.778 | 0.889 | 0.722 | 0.632 | 1.000 | 0.970 | 0.126 | 4943 |

The 9 questions were written from the repository and expect its sections only, so a site page that answers one counts as a miss: `derive.html` now ranks above the README for the derive dependencies, `json.html` above it for the JSON round trip. They cannot show what the site adds (field attributes, hand-written impls), which the three questions in `DOCS-SITE.md` do. By Task 14's rule the corpus does not set serde's `docsUrl`.

## M7 close (2026-12-27)

`scripts/eval-m7.sh --strict --baseline eval/runs/m7-before.json --out eval/runs/m7-final.json` on the branch at `1b63e3d`, all 13 corpus libraries re-indexed (`EVAL_M7_PREPARE`), local `nomic-embed-text`. It **exits 1** on token waste, duplicate share and answer tokens: the milestone's eval gate is not met; **the owner accepted the deviation on 2026-12-28** (below).

| run | questions | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | answer tok | answer tok p95 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| before | all | 152 | 0.592 | 0.770 | 0.836 | 0.928 | 0.809 | 0.706 | 0.775 | 0.912 | 0.177 | 0.042 | 4299 | 4995 |
| after | all | 152 | 0.592 | 0.770 | 0.836 | 0.928 | 0.809 | 0.707 | 0.798 | 0.912 | 0.183 | 0.038 | 4336 | 4992 |
| before | tune | 125 | 0.592 | 0.792 | 0.840 | 0.928 | 0.816 | 0.713 | 0.781 | 0.910 | 0.181 | 0.040 | 4297 | 4996 |
| after | tune | 125 | 0.592 | 0.792 | 0.840 | 0.928 | 0.816 | 0.713 | 0.795 | 0.910 | 0.185 | 0.037 | 4333 | 4992 |
| before | holdout | 27 | 0.593 | 0.667 | 0.815 | 0.926 | 0.778 | 0.676 | 0.750 | 0.922 | 0.161 | 0.051 | 4307 | 4992 |
| after | holdout | 27 | 0.593 | 0.667 | 0.815 | 0.926 | 0.778 | 0.677 | 0.812 | 0.921 | 0.174 | 0.043 | 4352 | 4992 |
| before | version-upgrade | 15 | 0.600 | 0.733 | 0.800 | 0.933 | 0.800 | 0.693 | - | 0.900 | 0.055 | - | 4599 | - |
| after | version-upgrade | 15 | 0.600 | 0.733 | 0.800 | 0.933 | 0.800 | 0.694 | - | 0.903 | 0.054 | - | 4690 | - |

Latency is not gated; p50 74 to 75 ms, p95 99 to 141 ms in this run, taken straight after a re-index, not repeated.

**Production latency (the owner, 2026-12-28):** no minimum-CU raise, and `EMBEDDINGS_QUERY_TIMEOUT_SECONDS` stays 5. An uncached `/api/v2/context` p95 over 1 s is an accepted limit for now ([LATENCY.md](../m7/LATENCY.md)).

**Accepted deviation (the owner, 2026-12-28).** The strict gate is missed on token waste (+0.0003) and mean answer tokens (+37). It is accepted because code@10 rose from 0.775 to 0.798 and every hit and MRR metric held. `eval/baseline.json` and the gate are not changed. Token waste 0.9118 to 0.9121, duplicate share 0.177 to 0.183 (holdout 0.161 to 0.174), answer tokens 4299 to 4336. No hit, recall, MRR or code@10 figure drops in any split. The duplicate and history shares are within the M6 close values the owner accepted (0.193 and 0.044). Token waste and answer tokens were not covered by that, which is why they needed this decision. 30 of the 152 returned lists or their token counts changed. The answer is filled to a token budget, so what left the index made room for other sections; no setting was changed to make these numbers, as that would be tuning to the eval.

| questions | answer tokens | what changed | why |
| --- | --- | --- | --- |
| django-newer-4 | 2005 to 3748 (rank 1 both) | 24 short "Dropped support for ..." sections of old release notes (`releases/0.96` to `5.1`) gone; 6.0 and 6.1 notes, `ref/databases.txt` and other pages, longer, take their places | the release history cap (brief item 1) |
| django-release-2 | 2477 to 3548 (rank 1 both) | 22 one-line release-note sections of old versions gone; the newest notes, `internals/release-process.txt` and `internals/deprecation.txt` in their places | the same |
| commander-required-1, -variadic-1, -ts-1 | +1015, +768, +841 (ranks unchanged) | `Readme_zh-CN.md` and `docs/zh-CN/` sections gone, English `Readme.md` and `docs/` sections in their places; these repeat one another more than the Chinese did (the library's duplicate share 0.163 to 0.236) | translated pages left out (brief item 2) |
| commander-help-1, -async-1 | +435, +330 | the same swap; `help-1` gains a code hit | the same |
| commander-subcommand-1, -option-1, -deprecated-1 | +239, -15, -221 (waste lower) | the same swap; `option-1` gains a code hit | the same |
| the other 20 | within 70 tokens | small reorderings | the re-index |

Two figures cancel within the waste line: the average of the per-question waste is unchanged (0.9112 to 0.9111); the pooled figure that `--strict` reads rises because the longer answers above weigh more.

**AsciiDoc and RDoc on the two thin repositories** (default branch on 2026-12-27, scratch database, local Ollama, with the later parser fixes `487c70c` and `96251cd`; no corpus library has such files, so the table above does not depend on them):

| repository (commit) | documents | snippets |
| --- | --- | --- |
| ruby/rake (`09a299d`; failed before M7) | 8 | 148 (51 code), 13,870 tokens |
| spring-projects/spring-boot (`f92bec5`; 2 documents and 6 snippets before M7) | 229 | 1,942 (596 code), 310,190 tokens; none holds `javadoc:`, `configprop:` or `xref:` |
