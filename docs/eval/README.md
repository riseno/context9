# Retrieval eval

How good are `query-docs` answers and the order of `resolve-library-id`? The eval answers with numbers, so every ranking change says by how much it helped (`RESULTS.md`), and every experiment says why it was kept or dropped (`DECISIONS.md`).

- `eval/libraries.json`: the corpus, each library pinned to a release tag, with the licence its repository should be found to have (`null` where the layout names none `license::detect` reads, as ripgrep's `COPYING`).
- `eval/questions/<library>.json`: the questions and the documentation sections that answer them.
- `eval/resolve.json`: library-name cases for `resolve-library-id`, run offline by `tests/eval_resolve_*.rs`.

## The stack

The eval has a Postgres and an Ollama of its own, never the demo's or the dev stack's, and its numbers come from its own database: `tests/` wipe the database they run against, so never point them at it.

```shell
scripts/eval-stack.sh up                # context9-eval-pg on 127.0.0.1:55461, context9-eval-ollama on 127.0.0.1:55462
eval "$(scripts/eval-stack.sh env)"     # DATABASE_URL, EMBEDDINGS_URL and the rest for the commands below
scripts/eval-stack.sh index             # library:add --ref <tag> --sync for each library not indexed yet
scripts/eval-stack.sh down              # stops both containers; the data stays
```

Data lives under `EVAL_DATA_DIR` (default `$SCRATCH/context9-eval-data`): `pg/`, `ollama/` (the model) and `ingest/` (scratch checkouts). `index` skips a library whose default version is finalized and re-indexes one whose last run failed, so it can be run again after an interruption; it then works the queue, which holds the versions a run started (zod's `v3`, from its `docs-v3` folder). A re-index of your own that should build those needs `queue:work --queue=indexing --stop-when-empty` after it.

**Pinned tags.** Every library is indexed at a release tag, never a branch tip: reproducible numbers beat fresh docs. To move a library to a newer tag, change `ref`, re-index it (`library:remove`, then `index`), and start a new corpus version in `RESULTS.md`; a row compares only with rows of the same corpus version. The tags were the newest releases on 2026-12-23.

**Cost.** Embedding runs on the CPU. The Ollama container gets `EVAL_OLLAMA_CPUS` CPUs (default 6) and as many threads: Ollama otherwise starts a thread per CPU of the Docker VM, which the CPU quota starves, six times slower. At 6 CPUs it embeds about 700 tokens a second (0.4 s for a 300-token snippet), so the small libraries take minutes and django's 682 `.txt` files (6.5 MB) most of an hour. For a faster run, stop the container and serve a native Ollama with Metal on the same port (`OLLAMA_HOST=127.0.0.1:55462 ollama serve`, then `OLLAMA_HOST=127.0.0.1:55462 ollama pull nomic-embed-text`) before `index`; the vectors are the same model's. Raise `INGEST_MAX_LIBRARY_SNIPPETS` if a run stops at the cap. Embedding reuse makes a re-index of unchanged text cheap.

## Running it

```shell
eval "$(scripts/eval-stack.sh env)"
cargo run --bin context9-server -- eval:check                      # every expected section is in the index?
cargo run --bin context9-server -- eval:run --out eval/runs/x.json # the table, and the report as JSON
cargo run --bin context9-server -- eval:run --baseline eval/baseline.json --max-drop 0.01
```

`eval:run` takes `--library /owner/name`, `--split tune|holdout`, `--budget` (tokens per answer, 5000 as `query-docs`) and `--set key=value` (a `RETRIEVAL_*` setting for this run, as `--set candidates=50`). `scripts/eval-sweep.sh KEY v1 v2 …` runs the eval once per value and prints a table row each, tune and holdout side by side; that is how `RESULTS.md`'s sweeps were made. An expected section the index lacks is dropped from its question, and a question left with none is listed as not scored, never counted as a ranking miss; `eval:check` names the cause. `eval/baseline.json` is the report every change compares with.

`--strict --baseline <report>` is the gate for a change that may cost nothing: it prints before and after rows in `RESULTS.md`'s format and exits 1 listing every metric but latency that is worse at all, overall, per split and per library, over the questions both reports scored. It also exits 1 when the reports share no question, when a question of the baseline was not scored (`only_in_baseline`; `--library` and `--split` filter the baseline too), when a query failed and when a question expects another number of sections than before. Questions only the new run scored are listed (`only_in_new`) and not compared, and a baseline without `answer_tokens` is said not to be compared on it.

`scripts/eval-m6.sh [eval:run arguments]` does all of it on a second stack (`context9-m6-eval-pg` on 127.0.0.1:55492, `context9-m6-eval-ollama` on 55493, data in `$SCRATCH/context9-m6-eval`): it restores a fresh `pg_dump` of the eval stack's database (reading only), migrates, runs `eval:check` and then `eval:run`, in about a minute once built. Every run replaces that database, so nothing indexed into it survives. If the eval stack is down the last dump is used, and with no dump the corpus is indexed there (about an hour).

```shell
scripts/eval-m6.sh --strict --baseline eval/runs/m6-before.json --out eval/runs/m6-taskN.json
```

A change to parsing or ingest is measured only after a re-index, which the restore would undo: `EVAL_M6_PREPARE` is a shell command the script runs after the restore and the migrations and before `eval:check`, with the stack's environment exported. To re-index the whole corpus:

```shell
EVAL_M6_PREPARE='jq -r ".[].slug" eval/libraries.json | while read -r slug; do cargo run --bin context9-server -- library:reindex "$slug" --sync </dev/null; done' \
    scripts/eval-m6.sh --strict --baseline eval/runs/m6-before.json
```

The metrics, per question then averaged: hit@k (an expected section among the first k snippets), recall@5 (the share of expected sections among the first five), MRR (1 over the rank of the first hit), code@10 (of the `api` and `howto` questions, which ask for a code block, the share whose answer has a code snippet of an expected section among its first ten snippets; `--baseline` fails on a drop of it too), and over all answer tokens: token waste (outside the expected sections), duplicate share (in a snippet whose section, its file and title, came earlier in the answer) and history share (in release-history files, over the questions that do not ask about versions). `answer_tokens` (mean and p95) is the size of the whole text answer as rendered, headings, source lines and fences included, by `count_tokens`. Latency is the whole `query_context` call, the query's embedding included. A query that fails is scored as a miss and listed (`failed` in the report), so `EMBEDDINGS_URL=http://127.0.0.1:9/v1 eval:run` measures the full-text fallback.

## Writing questions

- Written by us from the pinned docs; no text copied from Context7 or from another question set. Phrase a question the way an agent asks while coding ("How do I sign a value with a salt so two signers never accept each other's tokens?"); at most half of the questions may reuse words of the heading they expect.
- At least 9 questions per library and 110 in all over 13 libraries; at least 10 of kind `version` (answered by a changelog or release notes), 20 that need a code block (`api` or `howto`), 5 `troubleshoot`; at least 12 for django, 8 of them answered only by its `.txt` files.
- Each expectation is the `{path, heading}` of the section a reader would accept as the answer (the heading matches a snippet title that contains it, case aside); add a second when two sections answer it.
- `id` is `<library-name>-<topic>-<n>`, unique; `tests/eval_questions.rs` checks the counts.

## Known parser gaps

Sections the parser does not produce, found while writing the questions:

- django's documentation is reStructuredText in `.txt` files, which are not read: 12 django questions cannot be scored on corpus B0 (Task 6 reads them).
- ripgrep's `FAQ.md` marks its questions with HTML headings (`<h3 name="...">`), which the Markdown parser does not read as headings: all 46 snippets are titled `FAQ`.
- commander's `CHANGELOG.md` gives each release a heading with only a link (`## [15.1.0] (2026-11-07)`) and puts everything under `### Fixed`, `### Changed`: those snippets are titled `Fixed` or `Changed`, without their version.
- A file whose text starts before its first heading gives an untitled snippet (`serde_core/README.md`, `crates-io.md`, ky's `readme.md`).

## Baseline findings

From `eval/baseline.json` (corpus B0, unmodified retrieval). 44 of 115 scored questions do not have an expected section first; the three worst libraries by MRR are click (0.541), ripgrep (0.578) and itsdangerous (0.610). The commonest patterns among those 44, counted from the report (a question can show several):

1. **One section takes several places** (16 questions): a section's prose snippet and its code snippets each take a rank, so the answer repeats it (requests' "POST Multiple Multipart-Encoded Files" three times before the expected one). 26.8 % of all answer tokens are in a snippet whose section already appeared (`duplicate_token_share` 0.268).
2. **Release history above documentation** (11 non-version questions): `CHANGES.md` "Version 8.0.0" first for two click questions, changelog entries in itsdangerous, tomli and commander answers. 17.5 % of the tokens of non-version answers are release history (`history_token_share` 0.175).
3. **An overview outranks the specific section** (12 questions): the README or index introduction ("picocolors", "MarkupSafe", ripgrep's "Why should I use ripgrep?") is near every question of its library.
4. **Titles that cannot help** (9 questions): ripgrep's `FAQ`, commander's `Added`/`Fixed`, untitled first sections (see Known parser gaps).
5. **The named version is not first** (4 of 10 version questions): "What changed in click 8.5.0?" ranks the 8.5.0 entry 16th behind other versions, as neither signal weighs the version number.

Sibling sections of one topic (click's "Boolean groups" before "Boolean flag pairs", ky's `totalTimeout` before `timeout`) also lose to each other; their titles carry the words that tell them apart, which a title boost (Task 13) can use.
