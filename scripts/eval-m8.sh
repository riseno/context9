#!/usr/bin/env bash
# The M8 eval on a stack of its own (context9-m8-eval-pg 127.0.0.1:55522, -ollama 127.0.0.1:55523,
# data in EVAL_M8_DATA_DIR, default $SCRATCH or $TMPDIR/context9-m8-eval): restore the stack's dump,
# eval:check, then eval:run.
#
#   scripts/eval-m8.sh [eval:run arguments]
#   scripts/eval-m8.sh --strict --baseline eval/runs/m8-before.json --out eval/runs/m8-latest.json
#
# Without arguments it writes eval/runs/m8-latest.json. Every run replaces this stack's database
# with the dump, eval.dump in the data directory. Until that dump has been saved by EVAL_M8_SAVE
# (below), a reachable context9-eval-pg is dumped over it first. Without either, a corpus already in
# this stack's own database (a data directory copied from another eval stack's) is dumped; an empty
# one is indexed here (about an hour of CPU).
#
# EVAL_M8_PREPARE is a shell command run after the restore and the migrations, before eval:check,
# with this stack's environment and a `server` function running context9-server. A change to
# ingest or parsing shows only after a re-index, e.g. every corpus library:
#
#   EVAL_M8_PREPARE='for slug in $(jq -r ".[].slug" eval/libraries.json); do
#       server library:reindex "$slug" --sync </dev/null
#   done
#   server queue:work --queue=indexing --stop-when-empty' scripts/eval-m8.sh ...
#
# (re-indexing fetches the repositories from GitHub; a library the dump lacks takes
# `server library:add <repo> --ref <ref> --sync`). The dump is left as it was, unless
# EVAL_M8_SAVE=1 makes the prepared database the new dump: that moves the reference every later
# --strict run starts from.
set -euo pipefail
cd "$(dirname "$0")/.."

export EVAL_PROJECT=context9-m8-eval EVAL_PG_PORT=55522 EVAL_OLLAMA_PORT=55523
export EVAL_DATA_DIR=${EVAL_M8_DATA_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m8-eval}
export EVAL_OLLAMA_CPUS=${EVAL_OLLAMA_CPUS:-2}
pg=$EVAL_PROJECT-pg
dump=$EVAL_DATA_DIR/eval.dump

dump_from() {
    if docker exec "$1" pg_dump -Fc -U postgres context9_eval >"$dump.partial"; then
        mv "$dump.partial" "$dump"
    else
        rm "$dump.partial"
        echo "$1 could not be dumped" >&2
        return 1
    fi
}

[ $# -gt 0 ] || set -- --out eval/runs/m8-latest.json

scripts/eval-stack.sh up
[ -e "$dump.saved" ] || dump_from context9-eval-pg || true
indexed=$(docker exec "$pg" psql -U postgres -d context9_eval -tAc "SELECT count(*) FROM library_versions WHERE state = 'finalized'")
[ -f "$dump" ] || [ "$indexed" = 0 ] || dump_from "$pg"
if [ -f "$dump" ]; then
    docker exec "$pg" dropdb -U postgres --force context9_eval
    docker exec "$pg" createdb -U postgres context9_eval
    docker exec -i "$pg" pg_restore -U postgres -d context9_eval --exit-on-error <"$dump"
else
    scripts/eval-stack.sh index
fi

eval "$(scripts/eval-stack.sh env)"
server() { cargo run --quiet --bin context9-server -- "$@"; }
export -f server
server migrate --force
if [ -n "${EVAL_M8_PREPARE:-}" ]; then
    bash -euo pipefail -c "$EVAL_M8_PREPARE"
    if [ -n "${EVAL_M8_SAVE:-}" ]; then
        dump_from "$pg"
        touch "$dump.saved"
    fi
fi
server eval:check
server eval:run "$@"
