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

Data lives under `EVAL_DATA_DIR` (default `/tmp/context9-eval-data`): `pg/`, `ollama/` (the model) and `ingest/` (scratch checkouts). `index` skips a library whose default version is finalized and re-indexes one whose last run failed, so it can be run again after an interruption.

**Pinned tags.** Every library is indexed at a release tag, never a branch tip: reproducible numbers beat fresh docs. To move a library to a newer tag, change `ref`, re-index it (`library:remove`, then `index`), and start a new corpus version in `RESULTS.md`; a row compares only with rows of the same corpus version. The tags were the newest releases on 2026-12-23.

**Cost.** Embedding runs on the CPU. The Ollama container gets `EVAL_OLLAMA_CPUS` CPUs (default 6) and as many threads: Ollama otherwise starts a thread per CPU of the Docker VM, which the CPU quota starves, six times slower. At 6 CPUs it embeds about 700 tokens a second (0.4 s for a 300-token snippet), so the small libraries take minutes and django's 682 `.txt` files (6.5 MB) most of an hour. For a faster run, stop the container and serve a native Ollama with Metal on the same port (`OLLAMA_HOST=127.0.0.1:55462 ollama serve`, then `OLLAMA_HOST=127.0.0.1:55462 ollama pull nomic-embed-text`) before `index`; the vectors are the same model's. Raise `INGEST_MAX_LIBRARY_SNIPPETS` if a run stops at the cap. Embedding reuse makes a re-index of unchanged text cheap.
