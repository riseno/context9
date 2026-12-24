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

## Cross-encoder rerank: dropped (Task 15)

`BAAI/bge-reranker-base` (MIT, revision `2cfc18c`) in Text Embeddings Inference `cpu-arm64-1.10.1`, as the container `context9-eval-rerank` (4 CPUs, 2.5 GB: at 1.5 GB it was killed for memory while loading the model), reordering the first `RERANK_TOP_N=30` snippets of each answer. Corpus B1 with the Task 13 settings; the largest version is django's, 10,453 snippets.

| | without | with, 60 s timeout | with, the default 1.5 s timeout |
| --- | --- | --- | --- |
| all: hit@5 / MRR | 0.874 / 0.737 | 0.858 / 0.668 | 0.874 / 0.737 |
| tune: hit@5 / MRR | 0.877 / 0.741 | 0.830 / 0.640 | 0.877 / 0.741 |
| holdout: hit@5 / MRR | 0.857 / 0.715 | 1.000 / 0.807 | 0.857 / 0.715 |
| token waste | 0.937 | 0.939 | 0.937 |
| p50 / p95 ms | 285 / 1054 | 13,722 / 21,766 | 1,889 / 2,686 |
| the rerank call, p50 / p95 | — | 13.5 s / 21.5 s (with minus without, per question) | every call timed out |

The gate wanted +0.03 hit@5 or MRR at no more than 1,000 ms on p95. With time to answer, the cross-encoder ranks 19 questions better and 37 worse: MRR falls 0.069 overall and 0.101 on tune, while the 21 holdout questions gain 0.092, a split too small to outweigh tune. A call takes 13.5 s for 30 snippets of up to 2,000 characters on four CPU cores, twenty times the latency budget; at its default timeout every call gives up, and the answer is the one without it plus 1.5 s. Both conditions fail, so the implementation is reverted (`git revert` of `feat(retrieval): optional cross-encoder rerank`); its degrade-path tests went with it.

Measure again with a GPU or a much smaller cross-encoder (the latency is the blocker on this hardware), or when a version reaches 104,530 snippets (ten times django's) or any library's version passes 50,000, as the fused ranking's misses then grow with the corpus.

## HNSW: not added (Task 16)

The numbers are in `docs/spikes/retrieval-latency.md`. Against Decision 11's gate:

| Condition | Bench (random vectors, one version) | Real corpus (B1, django's 10,453 snippets the largest version) |
| --- | --- | --- |
| p95 at least halved | yes: 246 → 14 ms at 100k, 1,565 → 20 ms at 300k (`psql`) | no: eval p95 783 → 464 ms (1.7 times), as the query embedding takes most of a call |
| top-50 recall at least 0.95 | no: 0.000 to 0.040, an artefact of uniform random vectors | yes: 0.997 over 50 django queries |
| the eval not lower | — | no: hit@5 0.874 → 0.866, MRR 0.737 → 0.729, all of it django (0.667 / 0.552 → 0.600 / 0.487) |

Not met, so nothing in `src/` changed but the `ponytail:` comment in `search.rs`, which now names the measured ceiling. The index would also cost a build per re-index (22 s for the eval's 12,698 rows; 42 minutes for 300,000 with 256 MB of build memory, more than the Docker VM can spare) and, as one index over every version, a filtered scan that `hnsw.max_scan_tuples` (20,000) can cut short for a small version in a large table. Measure again, with the eval, once a version passes 100,000 snippets of real text (ten times django's).

## The M4 review (2026-12-24)

An independent review (no-go until H1 and H2 were fixed) reproduced every number and found two regressions the eval could not see. The calls taken, with their numbers in `RESULTS.md`:

- **One snippet per section dropped the answering code (H2).** A section's prose and code were one group, so a section whose prose ranked first lost its code block: code@10 fell from 0.775 at B1 to 0.500. A section now gives its best code snippet and its best prose snippet (`RETRIEVAL_PER_SECTION` counts each kind): code@10 0.800 for hit@5 0.874 → 0.850 and MRR 0.737 → 0.730, and none of the 127 first hits is worse than B1's. The "one section takes several places" row above counts a section's code and prose as one place; after the review they are two on purpose. Keying a section by its heading's occurrence, so two `Example` headings of one page stay two sections, needs a section ordinal from the parser and is not done.
- **A lone repository named like the package won with no star floor (H1).** Every on-demand pick now needs `ONDEMAND_MIN_STARS_SEARCH` (100; 50 to 300 all resolve the 49 recorded names right), the most-starred wins with twice the runner-up's stars, and repositories named like the package are weighed alone only within ten times the best of them, which keeps `regex` (rust-lang/regex beside GraalVM's 5-times-starred monorepo) and refuses `torch`'s 2-star gem. Maven groups anyone can claim (`io.github.*` and the like) answer a bare name last. `jwt` resolves to nothing: no registry's repository field names a repository with a clear lead (the RubyGem names /jwt/ruby-jwt only as its homepage), and each ecosystem's `jwt` is a different library. Registry downloads are not weighed: npm counts them on another service, PyPI gives none, and the registries count differently.
- **Full text needed every word of the question (M1).** In the fallback, any word now matches (127 of 127 answered, hit@5 0.622). Beside the vector ranking it still needs every word: ORing it there lowered MRR to 0.664 in the review's run.
- **An owner's title outranked the library of that name (M2).** ID matches come first, then title matches; only an operator library whose ID is the name stops an on-demand lookup.
- **Most of the trust score was the owner's to set (M3).** The score is now 4.5 stars, 2 repository age, 1 snippets (full at 50), 1.5 when an operator added it, and 1 for what the owner can move (registry provenance 0.4, freshness 0.3 as a penalty past a year, ratings 0.3). The review's squatter falls from 7.02 High to 3.96 Low, below the real library's 6.30.
- **The version rule's widening stays, its claim narrowed.** On holdout the narrow and the wide rule score alike (hit@5 0.857, MRR 0.706; history share 0.043 against 0.055), as both catch its one version question. Its false positives keep history at full weight and never drop a section, so `RESULTS.md` now says the history share is optimistic for real traffic. Narrowing it needs ordinary questions with numbers in them to measure against, which the question set lacks.

## The M4 review's deferred findings (M5 Task 5)

- **The language boost is a factor (m4 L9).** The additive 0.02 outweighed any rank: a first place in one ranking scores 1/61, about 0.016, so a snippet in the requested language ranked 100th went above it. A snippet in the requested language now scores `RETRIEVAL_LANGUAGE_BOOST` (1.15) times its own (`rank::language_weight`; 1 turns it off): it passes a snippet less than 15 % above it, and a first place stays above a 100th (1/61 against 1.15/160). No eval question names a language, so the eval cannot pick the value, as Task 13's sweep found for the addend; 127 of 127 answers are unchanged (`RESULTS.md`). 1.15 is the M5 plan's value (Task 5), not a measured one: revisit it once questions that name a language exist.
- **A root `conf.py` no longer makes every `.txt` reST (m4 L10).** One whose `source_suffix` names `.txt` now counts for `docs/`, `doc/` and a directory below the root holding an `index.txt` or `contents.txt`, so a repository's test data and fixtures stay out. A project whose Sphinx sources sit at its root next to that `conf.py` loses its `.txt` pages outside those directories; no corpus library is one (django's `conf.py` is `docs/conf.py`), so the corpus needs no re-index.
