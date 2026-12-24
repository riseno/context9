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

## LLM enrichment: removed (Task 14)

The "with" arm is a copy of the eval database (`context9_eval_enrich`) re-indexed with `ENRICH_ENABLED=true`, `llama3.2` (3B) on a native Ollama with Metal on the same Mac, `ENRICH_MAX_SNIPPETS=7000` (django needs 6,737); the relabelled snippets were embedded there too (its `nomic-embed-text` vectors match the eval Ollama's at cosine 0.9999999). The "without" arm is the Task 13 state on `context9_eval`. Both answer with the Task 13 retrieval settings.

| | without | with |
| --- | --- | --- |
| snippets enriched | — | 8,220 of 12,698 (65 %): 8,124 asked, 96 copied, 0 rejected, 0 failed |
| re-index time, all 12 libraries | 57 s (embeddings reused; django 32 s) | 4,376 s (django 3,613 s, click 232 s, commander 192 s): 77 times |
| questions scored | 127 | 96: 31 lost their expected section |
| hit@5 / MRR / token waste, the 96 both score | 0.885 / 0.762 / 0.934 | 0.688 / 0.548 / 0.950 |
| hit@5 / MRR, all scored | 0.874 / 0.737 (127) | 0.688 / 0.548 (96) |

The gate wanted +0.02 hit@5 or MRR, nothing dropping, and at most three times the indexing cost; it fails all three. Enrichment relabels every snippet with a blank description or a title under four characters, and every prose (`info`) snippet has a blank description (7,824 of them; 292 of 4,874 code snippets), so it replaces the heading of every prose section with the model's title: the heading the eval expects, and the one a reader recognises, is gone in 31 questions, and the generic titles rank worse in the rest. Keeping the heading and writing only the description would be the experiment to try again; it would still cost an LLM call per snippet, which on the CPU-only stack the corpus is indexed on (seconds per call) is far over the cost gate.

Removed: `src/ingest/enrich.rs`, `src/config/enrich.rs`, the `enrichment` AI provider, the workflow's enrich step, `tests/enrich.rs`, the `ENRICH_*` settings, and `snippets.enriched` (`2026_12_28_200000_drop_snippet_enriched`).

