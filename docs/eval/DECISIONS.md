# Eval decisions

What M4 kept, dropped or left unfixed, with the numbers behind each call. The runs are in `RESULTS.md`; the gates are Decision 11 of the M4 plan (`docs/superpowers/plans/2026-12-23-context9-m4-ranking.md`).

## Not fixed by tuning (Task 13)

After Tasks 6 to 13 (`eval/runs/t13.json`, corpus B1), 48 of the 127 questions do not have an expected section first (B0: 44 of 115). Against the baseline findings of `README.md`, counted from the first snippet of each such answer (a question can show two):

| Pattern | B0 | Now | Why it stays |
| --- | --- | --- | --- |
| One section takes several places | 16 | 0 | fixed by `RETRIEVAL_PER_SECTION=1` (Task 8) |
| Release history above documentation, non-version questions | 11 | 1 (itsdangerous-fallback-1, rank 2) | `RETRIEVAL_HISTORY_WEIGHT` lowers history, never filters it (Task 9) |
| An overview outranks the specific section | 12 | 10 (markupsafe 4, picocolors 2, ripgrep 2, serde 1, tomli 1) | the introduction shares the library's name and topic with every question; a title boost lifts it further (Task 13), and no knob weighs it down |
| Titles that cannot help | 9 | 3 (ripgrep's `FAQ`) | a parser gap: `FAQ.md` marks its questions with HTML headings (`README.md`, Known parser gaps) |
| The named version is not first | 4 of 10 | 4 of 12 (click-version-1 at 16, requests, markupsafe, tomli at 2) | neither ranking weighs the version number of a question against a release heading |
| A stub snippet first | — | 1 (click-testing-1: `.. currentmodule:: click.testing`, 8 tokens) | one case, so snippet quality scoring is not built |
| A sibling section of the same topic, or another section | — | 31, 4 of them django questions with no expected section anywhere in the answer | what the fused scores of two near sections cannot tell apart; a cross-encoder is the lever (Task 15) |
