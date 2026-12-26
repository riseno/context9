#!/usr/bin/env bash
# The M6 eval on a stack of its own (context9-m6-eval-pg 127.0.0.1:55492, -ollama 127.0.0.1:55493):
# restore a fresh read-only dump of the eval stack's database, eval:check, then eval:run.
#
#   scripts/eval-m6.sh [eval:run arguments]
#
# Without arguments it writes eval/runs/m6-before.json, or m6-latest.json once that exists. Every
# run replaces this stack's database with the dump; without the eval stack the last dump is used,
# and without a dump the corpus is indexed here (about an hour of CPU).
#
# EVAL_M6_PREPARE is a shell command run after the restore and the migrations, before eval:check,
# with this stack's environment: the place to re-index, as every run starts from the dump.
set -euo pipefail
cd "$(dirname "$0")/.."

export EVAL_PROJECT=context9-m6-eval EVAL_PG_PORT=55492 EVAL_OLLAMA_PORT=55493
export EVAL_DATA_DIR=${EVAL_M6_DATA_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m6-eval}
pg=$EVAL_PROJECT-pg
dump=$EVAL_DATA_DIR/eval.dump

if [ $# -eq 0 ]; then
    out=eval/runs/m6-before.json
    [ ! -e "$out" ] || out=eval/runs/m6-latest.json
    set -- --out "$out"
fi

scripts/eval-stack.sh up
if docker exec context9-eval-pg pg_dump -Fc -U postgres context9_eval >"$dump.partial"; then
    mv "$dump.partial" "$dump"
else
    rm "$dump.partial"
    echo "context9-eval-pg could not be dumped" >&2
fi
if [ -f "$dump" ]; then
    docker exec "$pg" dropdb -U postgres --force context9_eval
    docker exec "$pg" createdb -U postgres context9_eval
    docker exec -i "$pg" pg_restore -U postgres -d context9_eval --exit-on-error <"$dump"
else
    scripts/eval-stack.sh index
fi

eval "$(scripts/eval-stack.sh env)"
server() { cargo run --quiet --bin context9-server -- "$@"; }
server migrate --force
if [ -n "${EVAL_M6_PREPARE:-}" ]; then
    bash -euo pipefail -c "$EVAL_M6_PREPARE"
fi
server eval:check
server eval:run "$@"
