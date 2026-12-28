# Milestone 7: summary

**Quality and room on Starter. Nothing was released:** nothing was pushed, deployed, pruned, re-indexed or seeded on production. The deployer's steps are the launch list (Task 17). The ten items are in [REVIEW-LEDGER.md](REVIEW-LEDGER.md), checked by `tests/m7_ledger.rs`. The independent review (Task 17) found 4 Important and 10 Minor; each has a row in the ledger.

## What was built

| Task | Built | Evidence | Commits |
| --- | --- | --- | --- |
| 1 | The M7 eval stack, 15 version-upgrade questions, the reference run | [BASELINE.md](BASELINE.md) | `8e4a291` |
| 2 to 4 | One path classifier; translated pages, fixtures and generated files left out; release history capped at 40 snippets | `tests/ingest_selection.rs` | `cf947cf` to `470d9fd` |
| 5 | Past the file or byte cap the best files are indexed instead of the run failing | `tests/ingest_selection.rs` | `5ce5f0b` |
| 6 | AsciiDoc and RDoc readers | parser tests | `95a9933`, `487c70c`, `96251cd` |
| 7 | `library:prune-history`, `library:prune-translations` | [PRUNE-MEASURED.md](PRUNE-MEASURED.md) | `863812e`, `ac1d3ea` |
| 8 | A cancelled ranking answers from full text; no 500 | [FASTAPI-500.md](FASTAPI-500.md) | `053a015` |
| 9 | A failed first run holds no place and can be retried | `tests/seed_command.rs` | `2924f2c` |
| 10 | A docs-site switch per library, off until a licence check is recorded | `tests/library_commands.rs`, `tests/ingest_website.rs` | `ce56025` |
| 11, 12 | Phase timings; where an uncached request spends its time. Task 13's fixes were not taken: the numbers support none | [LATENCY.md](LATENCY.md) | `b1cc600`, `108cd1d`, `dc633c0` |
| 14 | Seeding in batches that stop on time and size | [SEED-RESUME.md](SEED-RESUME.md) | `edb5d56` |
| 15 | Node on Cloud: the pin is ignored | [NODE.md](NODE.md) | `1b63e3d` |
| 16 | Costs from production's numbers, the eval close-out, this summary and the ledger | [COSTS.md](../COSTS.md#the-seeded-launch-corpus) | the commit that adds this file |

## Eval, before and after

`eval/runs/m7-before.json` against `eval/runs/m7-final.json`, every corpus library re-indexed. The splits and the per-question account are in [RESULTS.md](../eval/RESULTS.md), "M7 close".

| metric | all 152, before | after | version-upgrade 15, before | after |
| --- | --- | --- | --- | --- |
| hit@1 | 0.592 | 0.592 | 0.600 | 0.600 |
| hit@3 | 0.770 | 0.770 | 0.733 | 0.733 |
| hit@5 | 0.836 | 0.836 | 0.800 | 0.800 |
| hit@10 | 0.928 | 0.928 | 0.933 | 0.933 |
| recall@5 | 0.809 | 0.809 | 0.800 | 0.800 |
| MRR | 0.706 | 0.707 | 0.693 | 0.694 |
| code@10 | 0.775 | 0.798 | - | - |
| token waste | 0.912 | 0.912 (+0.0003) | 0.900 | 0.903 |
| duplicate share | 0.177 | 0.183 | 0.055 | 0.054 |
| history share | 0.042 | 0.038 | - | - |
| answer tokens | 4299 | 4336 | 4599 | 4690 |

**The eval gate is not met; the owner accepted the deviation on 2026-12-28**, as code@10 rose and every hit and MRR metric held. `--strict` exits 1: token waste .9118 to .9121 and answer tokens 4299 to 4336, neither of which may rise by the plan; the duplicate share, .177 to .183, is within the .193 accepted at M6. No hit or recall figure drops. [RESULTS.md](../eval/RESULTS.md), "M7 close", says why.

## Room

At production's 7,350 bytes a snippet the corpus fits in the memory of 1 CU: 58 % where seeding stops and 69 % at `LIBRARY_CAP=300`, after the prunes (73 % and 86 % without them). [COSTS.md](../COSTS.md#the-seeded-launch-corpus) has the arithmetic and what is assumed in it.

## Not verified

- Nothing was measured on production. The fastapi cause is reproduced, not read from its logs.
- The uncached p95 under 1 s and cold p95 under 3 s are not shown to be reached. The owner accepted an uncached p95 over 1 s for now (2026-12-28): no minimum-CU raise, and the query embedding timeout stays 5 s.
- Production's translated pages outside fastapi, and the CU's memory and scaling, are not measured.
- Whether Cloud offers a Node Runtime setting for this application.
- `cargo deny check` was not run: cargo-deny is not installed here.
