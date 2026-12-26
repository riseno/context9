#!/usr/bin/env bash
# The retrieval eval's own Postgres and Ollama, apart from the demo and dev stacks, with the
# corpus of eval/libraries.json indexed at its pinned tags.
#
#   scripts/eval-stack.sh up      start context9-eval-pg (127.0.0.1:55461) and context9-eval-ollama
#                                 (127.0.0.1:55462), pull the embedding model, run the migrations
#   scripts/eval-stack.sh index   add and index (--sync) every corpus library not indexed yet
#   scripts/eval-stack.sh env     print the export lines the eval commands need
#   scripts/eval-stack.sh down    stop both containers; the data stays
#
# Data lives under EVAL_DATA_DIR (default $SCRATCH/context9-eval-data). The Ollama container
# gets EVAL_OLLAMA_CPUS CPUs (default 6), so indexing leaves the machine usable.
# A second stack takes EVAL_PROJECT (the containers' prefix, default context9-eval), EVAL_PG_PORT,
# EVAL_OLLAMA_PORT and an EVAL_DATA_DIR of its own.
set -euo pipefail
cd "$(dirname "$0")/.."

data=${EVAL_DATA_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-eval-data}
project=${EVAL_PROJECT:-context9-eval}
pg=$project-pg
ollama=$project-ollama
pg_port=${EVAL_PG_PORT:-55461}
ollama_port=${EVAL_OLLAMA_PORT:-55462}
model=nomic-embed-text
cpus=${EVAL_OLLAMA_CPUS:-6}

env_lines() {
    cat <<EOF
export DATABASE_URL=postgres://postgres:password@127.0.0.1:$pg_port/context9_eval
export EMBEDDINGS_URL=http://127.0.0.1:$ollama_port/v1
export EMBEDDINGS_TIMEOUT_SECONDS=600
export INGEST_WORK_DIR=$data/ingest
export ONDEMAND_ENABLED=false
export APP_ENV=local
EOF
}

running() { [ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" = true ]; }

# A port someone else listens on would send the eval to their database.
ensure_free() {
    local name=$1 port=$2
    if ! running "$name" && nc -z 127.0.0.1 "$port" 2>/dev/null; then
        echo "port $port is taken by something other than $name; refusing" >&2
        exit 1
    fi
}

start() {
    local name=$1
    shift
    if running "$name"; then
        return
    fi
    if docker inspect "$name" >/dev/null 2>&1; then
        docker start "$name" >/dev/null
    else
        docker run -d --name "$name" "$@" >/dev/null
    fi
    echo "$name: started"
}

server() {
    local target
    target=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)
    cargo build --quiet --bin context9-server
    # shellcheck disable=SC1090 # the lines env_lines prints
    (eval "$(env_lines)" && "$target/debug/context9-server" "$@")
}

up() {
    ensure_free "$pg" "$pg_port"
    ensure_free "$ollama" "$ollama_port"
    mkdir -p "$data/pg" "$data/ollama" "$data/ingest"
    start "$pg" -p "127.0.0.1:$pg_port:5432" -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9_eval \
        -v "$data/pg:/var/lib/postgresql/data" pgvector/pgvector:pg17
    start "$ollama" -p "127.0.0.1:$ollama_port:11434" --cpus "$cpus" \
        -e OLLAMA_NUM_PARALLEL=1 -e OLLAMA_KEEP_ALIVE=-1 -v "$data/ollama:/root/.ollama" ollama/ollama
    until docker exec "$pg" pg_isready -U postgres -d context9_eval >/dev/null 2>&1; do sleep 1; done
    until docker exec "$ollama" ollama list >/dev/null 2>&1; do sleep 1; done
    docker exec "$ollama" ollama pull "$model" >/dev/null
    # Ollama starts a thread per CPU of the Docker VM, which the quota then starves (six times
    # slower); the same weights with as many threads as CPUs give the same vectors.
    printf 'FROM %s\nPARAMETER num_thread %s\n' "$model" "$cpus" >"$data/ollama/Modelfile.eval"
    docker exec "$ollama" ollama create "$model" -f /root/.ollama/Modelfile.eval >/dev/null 2>&1
    server migrate --force
}

psql_value() { docker exec "$pg" psql -U postgres -d context9_eval -tAc "$1"; }

index() {
    local slug repo ref state
    jq -r '.[] | "\(.slug) \(.repo) \(.ref)"' eval/libraries.json | while read -r slug repo ref; do
        state=$(psql_value "SELECT v.state FROM libraries l JOIN library_versions v
                            ON v.library_id = l.id AND v.is_default WHERE l.slug = '$slug'")
        case "$state" in
            finalized) echo "$slug: indexed" ;;
            "") server library:add "$repo" --ref "$ref" --sync </dev/null ;;
            *) server library:reindex "$slug" --sync </dev/null ;;
        esac
    done
    # The versions a default run starts, such as a versioned doc folder's, are queued, --sync or not.
    server queue:work --queue=indexing --stop-when-empty
}

down() {
    local name
    for name in "$pg" "$ollama"; do
        if running "$name"; then
            docker stop "$name" >/dev/null
            echo "$name: stopped"
        fi
    done
}

case "${1:-}" in
    up | index | down) "$1" ;;
    env) env_lines ;;
    *)
        echo "usage: $0 {up|index|env|down}" >&2
        exit 2
        ;;
esac
