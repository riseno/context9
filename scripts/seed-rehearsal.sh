#!/usr/bin/env bash
# The M6 seeding rehearsal (docs/m6/SEED-REHEARSAL.md): library:seed on 30 of the list's entries
# against a scratch database, the worker killed half-way, then a second run that must change nothing.
#
#   GITHUB_TOKEN=$(gh auth token) scripts/seed-rehearsal.sh        the whole rehearsal
#   scripts/seed-rehearsal.sh down                                 remove what it made
#
# Postgres is a container (context9-m6-seed-pg, 127.0.0.1:55494). Ollama runs natively on
# 127.0.0.1:55495 (a 2-CPU Docker engine is too slow to embed), never on 11434. Everything it writes
# is under SEED_DATA_DIR. The containers' and Ollama's state stays up afterwards, for the numbers.
set -euo pipefail
cd "$(dirname "$0")/.."

root=${SEED_DATA_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m6-seed}
data=$root/rehearsal
models=$root/ollama-models
logs=$data/logs
pg=context9-m6-seed-pg
pg_port=55494
ollama_port=55495
ollama_bin=${OLLAMA_BIN:-ollama}
drain_seconds=${DRAIN_SECONDS:-7200}

stop_pid() {
    [ -f "$1" ] || return 0
    kill "$(cat "$1")" 2>/dev/null || true
    rm "$1"
}

down() {
    stop_pid "$data/worker.pid"
    stop_pid "$data/ollama.pid"
    docker rm -f "$pg" >/dev/null 2>&1 || true
    rm -rf "$data" "$models"
}

if [ "${1:-}" = down ]; then
    down
    exit 0
fi
: "${GITHUB_TOKEN:?set GITHUB_TOKEN}"
export GITHUB_TOKEN

for port in $pg_port $ollama_port; do
    if nc -z 127.0.0.1 "$port" 2>/dev/null; then
        echo "port $port is taken (scripts/seed-rehearsal.sh down removes an earlier run); refusing" >&2
        exit 1
    fi
done
mkdir -p "$data/ingest" "$logs" "$models"

export APP_ENV=local ONDEMAND_ENABLED=false
export DATABASE_URL=postgres://postgres:password@127.0.0.1:$pg_port/context9_seed
export EMBEDDINGS_URL=http://127.0.0.1:$ollama_port/v1 EMBEDDINGS_TIMEOUT_SECONDS=600
export INGEST_WORK_DIR=$data/ingest
export LIBRARY_CAP=30 SEED_RESERVE=5 SEED_MAX_INFLIGHT=2

cargo build --quiet --bin context9-server
bin=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug/context9-server

if [ ! -d "$models/manifests" ] && [ -d "${SCRATCH:-${TMPDIR:-/tmp}}/context9-m6-eval/ollama/models" ]; then
    cp -R "${SCRATCH:-${TMPDIR:-/tmp}}/context9-m6-eval/ollama/models/." "$models"
fi
OLLAMA_HOST=127.0.0.1:$ollama_port OLLAMA_MODELS=$models OLLAMA_NUM_PARALLEL=1 OLLAMA_KEEP_ALIVE=-1 \
    nohup "$ollama_bin" serve >"$logs/ollama.log" 2>&1 &
echo $! >"$data/ollama.pid"
docker run -d --name "$pg" -p "127.0.0.1:$pg_port:5432" -e POSTGRES_PASSWORD=password \
    -e POSTGRES_DB=context9_seed --tmpfs /var/lib/postgresql/data pgvector/pgvector:pg17 >/dev/null
until curl -sf "http://127.0.0.1:$ollama_port/api/version" >/dev/null; do sleep 1; done
OLLAMA_HOST=127.0.0.1:$ollama_port "$ollama_bin" pull nomic-embed-text >"$logs/pull.log" 2>&1
# Over TCP: the image's first start listens on the socket only, before it restarts.
until docker exec "$pg" pg_isready -h 127.0.0.1 -U postgres -d context9_seed >/dev/null 2>&1; do sleep 1; done

sql() { docker exec "$pg" psql -U postgres -d context9_seed -At -F ' | ' -v ON_ERROR_STOP=1 -c "$1"; }
stamp() { date -u +%H:%M:%S; }
# Runs one command, keeping it and its output.
step() {
    local log=$logs/$1.log
    shift
    { echo "\$ $*"; "$bin" "$@"; } 2>&1 | tee "$log"
}
start_worker() {
    nohup "$bin" queue:work --queue=indexing,default --concurrency=2 >>"$logs/worker.log" 2>&1 &
    echo $! >"$data/worker.pid"
    echo "$(stamp) worker started, pid $!"
}
served() { sql "select count(*) from library_versions where generation > 0"; }
# The indexing versions' snippets with and without a vector.
partial() {
    sql "select l.slug, v.state, count(*) filter (where s.embedding is not null) as embedded,
                count(s.id) filter (where s.embedding is null) as left_to_embed
         from library_versions v join libraries l on l.id = v.library_id
         left join snippets s on s.library_version_id = v.id and s.generation > v.generation
         where v.state in ('queued', 'indexing') group by 1, 2 order by 1"
}
jobs() { sql "select id, queue, attempts, reserved_at is not null as reserved from jobs order by id"; }
snapshot() {
    sql "select l.slug, v.id, v.state, v.generation, v.commit_sha, v.total_snippets, v.indexed_at
         from library_versions v join libraries l on l.id = v.library_id order by 1, 2"
    sql "select 'workflow runs', count(*) from workflow_runs"
    sql "select 'index runs', count(*) from index_runs"
    sql "select 'snippet rows', count(*), max(id) from snippets"
}
# Until no version is queued or indexing and no job is left.
drain() {
    local deadline=$((SECONDS + drain_seconds))
    until [ "$(sql "select (select count(*) from library_versions where state in ('queued', 'indexing'))
                         + (select count(*) from jobs)")" = 0 ]; do
        if [ $SECONDS -ge $deadline ]; then
            echo "$(stamp) not drained after ${drain_seconds}s:"
            partial
            return 1
        fi
        sleep 5
    done
    echo "$(stamp) queue drained"
}

step migrate migrate --force
step dry-run library:seed --dry-run --sample 30

: >"$logs/worker.log"
start_worker
echo "$(stamp) library:seed --sample 30"
"$bin" library:seed --sample 30 >"$logs/seed-1.log" 2>&1 &
seed_pid=$!

{
    # Half of the 25 served, and a run caught with some of its snippets embedded.
    until [ "$(served)" -ge 12 ] && partial | awk -F' [|] ' '$3 > 0 && $4 > 0 { found = 1 } END { exit !found }'; do
        if ! kill -0 $seed_pid 2>/dev/null && [ "$(sql "select count(*) from jobs")" = 0 ]; then
            echo "the run finished before the worker could be killed" >&2
            exit 1
        fi
        sleep 1
    done
    echo "$(stamp) kill -9 of the worker, $(served) served"
    kill -9 "$(cat "$data/worker.pid")"
    sleep 5
    echo "-- jobs (id | queue | attempts | reserved)"
    jobs
    echo "-- unfinished (library | state | embedded | left)"
    partial
    start_worker
    echo "$(stamp) workflow:recover"
    "$bin" workflow:recover
} 2>&1 | tee "$logs/kill.log"

wait $seed_pid
cat "$logs/seed-1.log"
status=0
drain 2>&1 | tee "$logs/drain.log" || status=1
echo "-- index runs of the versions that were unfinished at the kill, and failed jobs" | tee -a "$logs/drain.log"
sql "select count(*) from failed_jobs" | tee -a "$logs/drain.log"

snapshot >"$logs/before.txt"
step seed-2 library:seed --sample 30
sleep 30
snapshot >"$logs/after.txt"
if diff "$logs/before.txt" "$logs/after.txt" | tee "$logs/idempotence.diff"; then
    echo "second run: no library, version, run or snippet row changed" | tee -a "$logs/idempotence.diff"
else
    status=1
fi

step report library:seed --report --sample 30
{
    echo "-- per library (slug | snippets | tokens | documents | doc bytes | history-file snippets)"
    sql "select l.slug, v.total_snippets, v.total_tokens, count(distinct d.id), (select sum(bytes) from documents
                where library_version_id = v.id), count(s.id) filter (where d.path ~* '(^|/)(changelog|changes|history|releases?)')
         from libraries l join library_versions v on v.library_id = l.id
         left join documents d on d.library_version_id = v.id left join snippets s on s.document_id = d.id
         group by l.slug, v.id order by 2 desc"
    echo "-- served libraries, snippets, tokens, mean, median"
    sql "select count(*), sum(total_snippets), sum(total_tokens), round(avg(total_snippets)),
                percentile_cont(0.5) within group (order by total_snippets) from library_versions where generation > 0"
    echo "-- snippets embedded, reused"
    sql "select sum((output::jsonb ->> 'embedded')::int), sum((output::jsonb ->> 'reused')::int)
         from workflow_steps where name like 'embed%'"
    echo "-- seconds with an embed step running; seconds from first run to last; summed fetch seconds"
    sql "with steps as (select started_at s, finished_at f from workflow_steps where name like 'embed%'),
              ordered as (select s, f, max(f) over (order by s, f rows between unbounded preceding and 1 preceding) before from steps),
              grouped as (select s, f, count(*) filter (where before is null or s > before) over (order by s, f) island from ordered)
         select round(sum(seconds)) from (select extract(epoch from max(f) - min(s)) seconds from grouped group by island) islands"
    sql "select round(extract(epoch from max(finished_at) - min(created_at))) from workflow_runs"
    sql "select round(sum(extract(epoch from finished_at - started_at))) from workflow_steps where name = 'fetch and parse'"
    echo "-- snippets table with indexes (bytes), rows, database (bytes)"
    sql "select pg_total_relation_size('snippets'), (select count(*) from snippets), pg_database_size('context9_seed')"
} | tee "$logs/stats.log"
stop_pid "$data/worker.pid"
echo "logs: $logs. 'scripts/seed-rehearsal.sh down' removes the database, Ollama and the data."
# Non-zero when the queue did not drain or the second run changed something.
exit $status
