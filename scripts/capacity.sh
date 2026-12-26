#!/usr/bin/env bash
# Capacity measurements for docs/COSTS.md, against the rehearsal stack (deploy/rehearse.sh up).
#
#   scripts/capacity.sh index    embedding throughput at batch sizes 1, 8 and 32, with docker stats alongside
#   scripts/capacity.sh storage  heap, TOAST and index bytes per table, bytes per snippet and per library
#   scripts/capacity.sh latency  synthetic 1024-dim rows in one version to 100k, 500k and 1M; the retrieval query at
#                                1, 4 and 16 callers on 1 CU and 0.25 CU, cold and warm; --hnsw runs the M4 gate
#   scripts/capacity.sh hnsw     (after latency) the M4 gate for HNSW on the 1M-row version
#   scripts/capacity.sh ram      one docker stats sample of every context9 container
#   add --dry-run to print what a mode would do
#
# Raw output goes under $OUT (default $SCRATCH/context9-m5-capacity). The latency database is the throwaway
# container context9-m5-cap-pg (pgvector/pgvector:pg17, data under $OUT/pgdata), whose CPU and memory are set with
# `docker update` to Serverless Postgres's 1 CU (1 vCPU, 4 GB) and 0.25 CU (0.25 vCPU, 1 GB). The query is the one
# in src/retrieval/search.rs (vector and full-text candidates, joined), run by pgbench inside the container.
set -euo pipefail

out=${OUT:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m5-capacity}
rehearsal=${REHEARSAL_PROJECT:-context9-m5-rehearsal}
pg=$rehearsal-postgres-1
cap=context9-m5-cap-pg
cap_port=${CAP_PORT:-55490}
dims=1024
space=qwen/qwen3-embedding-8b@1024
sizes=${SIZES:-"100000 500000 1000000"}
callers=${CALLERS:-"1 4 16"}
callers_small=${CALLERS_SMALL:-"1 4"}   # on 0.25 CU a 16-caller run of the larger sizes takes many minutes
seconds=${SECONDS_PER_RUN:-30}
dry=false

die() { echo "capacity: $*" >&2; exit 1; }
say() { echo "capacity: $*"; }
run() { if $dry; then echo "  would run: $*"; else "$@"; fi; }
rsql() { docker exec -i "$pg" psql -U postgres -d context9 -At -v ON_ERROR_STOP=1 "$@"; }
csql() { docker exec -i "$cap" psql -U postgres -d cap -At -v ON_ERROR_STOP=1 "$@"; }

# ---- index: embedding throughput on this CPU --------------------------------------------------------------------
index() {
    say "index: Ollama nomic-embed-text at 768 dimensions through $rehearsal, batch sizes 1, 8 and 32"
    $dry && { echo "  would embed 128 real snippets (title, description and content cut to 6000 characters) at each size"; return; }
    mkdir -p "$out/index"
    rsql -c "SELECT json_agg(left(title || E'\n' || description || E'\n' || content, 6000))
             FROM (SELECT * FROM snippets WHERE embedding IS NOT NULL ORDER BY id LIMIT 128 OFFSET 5000) s" >"$out/index/texts.json"
    (while sleep 2; do docker stats --no-stream --format '{{.Name}} {{.CPUPerc}} {{.MemUsage}}' | grep "^$rehearsal" ; done) >"$out/index/stats.txt" &
    local sampler=$!
    python3 - "$out/index/texts.json" "$rehearsal" <<'PY' | tee "$out/index/throughput.txt"
import json, subprocess, sys, time
texts = json.load(open(sys.argv[1]))
worker = f"{sys.argv[2]}-worker-1"
def post(batch):
    body = json.dumps({"model": "nomic-embed-text", "input": ["search_document: " + t for t in batch]})
    started = time.time()
    done = subprocess.run(["docker", "exec", "-i", worker, "curl", "-s", "-f", "-X", "POST", "-H", "Content-Type: application/json",
                           "-d", "@-", "http://embeddings:11434/v1/embeddings"], input=body.encode(), capture_output=True)
    if done.returncode: sys.exit("embed failed: " + done.stderr.decode()[:200])
    return time.time() - started
post(texts[:2])  # load the model
print("batch  snippets  seconds  snippets/s")
for size in (1, 8, 32):
    started = time.time()
    for i in range(0, len(texts), size): post(texts[i:i + size])
    took = time.time() - started
    print(f"{size:>5}  {len(texts):>8}  {took:>7.1f}  {len(texts) / took:>10.2f}")
PY
    kill "$sampler" 2>/dev/null || true
    say "peak container memory and CPU while embedding: $out/index/stats.txt"
}

# ---- storage -------------------------------------------------------------------------------------------------
storage() {
    say "storage: sizes in the rehearsal database"
    $dry && { echo "  would print heap, TOAST and index bytes of each table, bytes per snippet, and snippets per library"; return; }
    mkdir -p "$out/storage"
    {
        rsql -F ' | ' -c "SELECT c.relname AS table, c.reltuples::bigint AS rows,
                 pg_relation_size(c.oid) AS heap_bytes, coalesce(pg_total_relation_size(c.reltoastrelid), 0) AS toast_bytes,
                 pg_indexes_size(c.oid) AS index_bytes, pg_total_relation_size(c.oid) AS total_bytes
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = 'public' AND c.relkind = 'r' AND pg_total_relation_size(c.oid) > 1000000 ORDER BY total_bytes DESC"
        echo "--- snippets: indexes"
        rsql -F ' | ' -c "SELECT indexrelid::regclass, pg_relation_size(indexrelid) FROM pg_index WHERE indrelid = 'snippets'::regclass"
        echo "--- bytes per snippet (total / rows), and the embedding column alone"
        rsql -F ' | ' -c "SELECT count(*), pg_total_relation_size('snippets') / count(*) AS bytes_per_snippet,
                 sum(pg_column_size(embedding)) / count(*) AS embedding_bytes, avg(token_count)::int AS avg_tokens FROM snippets"
        echo "--- snippets per library (served versions): min / median / p90 / max / mean"
        rsql -F ' | ' -c "WITH per AS (SELECT l.id, count(*) AS n FROM libraries l JOIN library_versions v ON v.library_id = l.id
                                         JOIN snippets s ON s.library_version_id = v.id GROUP BY l.id)
             SELECT min(n), percentile_cont(0.5) WITHIN GROUP (ORDER BY n), percentile_cont(0.9) WITHIN GROUP (ORDER BY n), max(n), avg(n)::int FROM per"
    } | tee "$out/storage/report.txt"
}

# ---- ram -------------------------------------------------------------------------------------------------------
ram() {
    say "ram: docker stats of every $rehearsal service and $cap"
    $dry && { echo "  would print one docker stats sample"; return; }
    mkdir -p "$out"
    docker stats --no-stream --format 'table {{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}\t{{.MemPerc}}' | grep -E "NAME|$rehearsal|$cap" | tee "$out/ram.txt"
}

# ---- latency ---------------------------------------------------------------------------------------------------
# cap_run starts the container on the data directory as it is; cap_up on an empty one.
cap_up() { rm -rf "${out:?}/pgdata"; mkdir -p "$out/pgdata"; cap_run; }
cap_run() {
    docker rm -f "$cap" >/dev/null 2>&1 || true
    docker run -d --name "$cap" --shm-size "${CAP_SHM:-1g}" -e POSTGRES_PASSWORD=password -e POSTGRES_DB=cap \
        -p "127.0.0.1:$cap_port:5432" -v "$out/pgdata:/var/lib/postgresql/data" pgvector/pgvector:pg17 \
        -c max_wal_size=8GB -c checkpoint_timeout=30min \
        -c maintenance_work_mem=1GB -c max_parallel_maintenance_workers=4 >/dev/null
    until docker exec "$cap" pg_isready -U postgres -d cap -q 2>/dev/null; do sleep 1; done
    sleep 2
}

cap_schema_and_pools() {
    # The real schema (every migration), no data.
    docker exec "$pg" pg_dump -U postgres -d context9 --schema-only --no-owner | docker exec -i "$cap" psql -U postgres -d cap -q -v ON_ERROR_STOP=1 >/dev/null
    csql -q <<'SQL'
INSERT INTO libraries (id, slug, kind, title, description, repo_url, state, origin, found_via, created_at, updated_at)
SELECT n, '/cap/lib' || n, 'git', 'lib' || n, 'synthetic', 'https://example.test/' || n, 'active', 'operator', 'operator', now(), now()
FROM generate_series(1, 101) n;
INSERT INTO library_versions (id, library_id, label, git_ref, is_default, state, generation, total_snippets, total_tokens, embedding_space, created_at, updated_at)
SELECT n, n, 'latest', 'main', true, 'finalized', 1, 0, 0, 'qwen/qwen3-embedding-8b@1024', now(), now() FROM generate_series(1, 101) n;
INSERT INTO documents (id, library_version_id, generation, path, kind, content_hash, bytes, title)
SELECT n, n, 1, 'docs/guide.md', 'md', md5(n::text), 100, 'Guide' FROM generate_series(1, 101) n;
-- 400 cluster centres and 20,000 texts of about 1.2 KB from a 3,000-word Zipf-like vocabulary (title and description short).
CREATE TABLE cap_centers AS SELECT i, (SELECT array_agg(random() - 0.5 ORDER BY j) FROM generate_series(1, 1024) j) AS v FROM generate_series(0, 399) i;
CREATE TABLE cap_texts AS
SELECT i, 'w' || floor(3000 * power(random(), 3))::int || ' w' || floor(3000 * power(random(), 3))::int || ' guide' AS title,
       (SELECT string_agg('w' || floor(3000 * power(random(), 3))::int, ' ') FROM generate_series(1, 12)) AS descr,
       (SELECT string_agg('w' || floor(3000 * power(random(), 3))::int, ' ') FROM generate_series(1, 150) WHERE i >= 0) AS content
FROM generate_series(0, 19999) i;
SQL
}

# cap_fill VERSION FROM TO: rows FROM..TO of one version, 4 sessions at once.
cap_fill() {
    local version=$1 from=$2 to=$3 step part lo hi
    step=$(( (to - from + 4) / 4 ))
    for part in 0 1 2 3; do
        lo=$(( from + part * step )); hi=$(( lo + step - 1 )); [[ $hi -le $to ]] || hi=$to
        [[ $lo -le $to ]] || continue
        csql -q <<SQL &
INSERT INTO snippets (library_version_id, document_id, generation, kind, title, description, language, code, content, source_url,
                      token_count, position, content_hash, embedding)
SELECT $version, $version, 1, 'info', t.title, t.descr, NULL, NULL, t.content, 'https://example.test/' || g,
       300, g, md5($version || '-' || g),
       (SELECT array_agg(c.v[j] + (random() - 0.5) * 0.4 ORDER BY j) FROM generate_series(1, 1024) j)::vector
FROM generate_series($lo, $hi) g
JOIN cap_texts t ON t.i = g % 20000 JOIN cap_centers c ON c.i = g % 400;
SQL
    done
    wait
}

cap_queries() {
    csql -q <<'SQL'
DROP TABLE IF EXISTS cap_q;
CREATE TABLE cap_q AS
SELECT k.n AS i, (SELECT array_agg(c.v[j] + (random() - 0.5) * 0.4 ORDER BY j) FROM generate_series(1, 1024) j)::vector AS v,
       'w' || floor(3000 * power(random(), 3))::int || ' w' || floor(3000 * power(random(), 3))::int || ' w' || floor(3000 * power(random(), 3))::int AS q
FROM generate_series(1, 200) AS k(n) JOIN cap_centers c ON c.i = (k.n * 7) % 400;
SQL
}

# The query of src/retrieval/search.rs for one version, as a pgbench script ($1 is the version id). `vec` is the exact scan,
# or with HNSW=1 the expression the partial index covers.
write_query() {
    local version=$1 vector='embedding' where='AND vector_dims(embedding) = 1024'
    [[ ${HNSW:-} == 1 ]] && { vector='embedding::vector(1024)'; where='AND vector_dims(embedding) = 1024'; }
    cat >"$out/query-$version.sql" <<SQL
\\set qi random(1, 200)
WITH q AS (SELECT v, q FROM cap_q WHERE i = :qi),
vec AS (
    SELECT id, rank() OVER (ORDER BY distance) AS r FROM (
        SELECT id, $vector <=> (SELECT v FROM q) AS distance FROM snippets
        WHERE library_version_id = $version AND embedding IS NOT NULL $where
          AND generation = (SELECT generation FROM library_versions WHERE id = $version AND embedding_space = '$space')
        ORDER BY distance LIMIT 100) nearest
), fts AS (
    SELECT id, rank() OVER (ORDER BY score DESC) AS r FROM (
        SELECT id, ts_rank_cd(tsv, terms) AS score
        FROM snippets, CAST(websearch_to_tsquery('english', (SELECT q FROM q))::text AS tsquery) AS terms
        WHERE library_version_id = $version AND tsv @@ terms
          AND generation = (SELECT generation FROM library_versions WHERE id = $version)
        ORDER BY score DESC LIMIT 100) matched
)
SELECT vec.r, fts.r, s.id, s.title, s.content, d.title FROM vec FULL JOIN fts ON fts.id = vec.id
JOIN snippets s ON s.id = COALESCE(vec.id, fts.id) JOIN documents d ON d.id = s.document_id ORDER BY s.id;
SQL
    docker cp "$out/query-$version.sql" "$cap:/query-$version.sql"
}

# bench VERSION CALLERS LABEL: p50/p95/p99 in ms from pgbench's per-transaction log
bench() {
    local version=$1 c=$2 label=$3
    docker exec "$cap" sh -c "rm -f /tmp/pgbench_log*; cd /tmp && pgbench -U postgres -d cap -n -f /query-$version.sql -c $c -j 1 -T $seconds -l >/dev/null 2>&1; cat /tmp/pgbench_log.*" |
        python3 -c '
import sys
latencies = sorted(int(line.split()[2]) / 1000 for line in sys.stdin if line.strip())
if not latencies: sys.exit("no transactions")
pick = lambda p: latencies[min(len(latencies) - 1, int(p * len(latencies)))]
print(f"{sys.argv[1]} | n={len(latencies)} | p50 {pick(.5):.0f} ms | p95 {pick(.95):.0f} ms | p99 {pick(.99):.0f} ms | {len(latencies) / float(sys.argv[2]):.1f} q/s" )' "$label" "$seconds" | tee -a "$out/latency.txt"
}

# set_size cpus memory
# Postgres's own memory settings follow the size, as Serverless Postgres's do: a quarter of the memory in shared buffers.
# The container is stopped first: lowering a running container's memory below what it holds (shared buffers, page cache) kills it.
set_size() {
    local mb=$(( ${2%g} * 1024 ))
    csql -q -c "ALTER SYSTEM SET shared_buffers = '$((mb / 4))MB'" -c "ALTER SYSTEM SET effective_cache_size = '$((mb * 3 / 4))MB'"
    docker stop "$cap" >/dev/null
    docker update --cpus "$1" --memory "$2" --memory-swap "$2" "$cap" >/dev/null
    docker start "$cap" >/dev/null
    until docker exec "$cap" pg_isready -U postgres -d cap -q 2>/dev/null; do sleep 1; done
}

restart_cap() { docker restart "$cap" >/dev/null; until docker exec "$cap" pg_isready -U postgres -d cap -q 2>/dev/null; do sleep 1; done; }

latency() {
    say "latency: synthetic rows to $sizes in one version (sizes $sizes), 100 more versions of 10,000, callers $callers, ${seconds}s per run"
    if $dry; then
        echo "  would start $cap (data under $out/pgdata), load the schema and pools, add rows in stages, and at each stage:"
        echo "  for 1 CU (--cpus 1 --memory 4g) and 0.25 CU (--cpus 0.25 --memory 1g): restart for a cold run, then a warm run, at each caller count"
        echo "  then 100 versions of 10,000 rows each, queried one at a time; with --hnsw, the M4 gate on the 1M version"
        return
    fi
    mkdir -p "$out"; : >"$out/latency.txt"
    # REUSE=1 HAVE=100000 carries on with the database a crashed run left, holding that many rows of version 1.
    if [[ ${REUSE:-} == 1 ]]; then cap_run; else cap_up; cap_schema_and_pools; fi
    local have=${HAVE:-0} size c
    for size in $sizes; do
        if [[ $size -gt $have ]]; then
            set_size 4 6g; restart_cap
            say "loading rows $((have + 1)) to $size into version 1"
            cap_fill 1 $((have + 1)) "$size"; have=$size
            csql -q -c "VACUUM ANALYZE snippets"
        fi
        [[ $size != "${sizes%% *}" || ${REUSE:-} == 1 ]] || cap_queries
        write_query 1
        say "size $(csql -c "SELECT pg_size_pretty(pg_total_relation_size('snippets'))") for $size rows"
        local cu
        for cu in "1 4g 1_CU" "0.25 1g 0.25_CU"; do
            set -- $cu
            [[ -z ${CU_ONLY:-} || $3 == "$CU_ONLY" ]] || continue
            set_size "$1" "$2"
            for c in $callers; do
                [[ $3 == 1_CU || " $callers_small " == *" $c "* ]] || continue
                restart_cap
                bench 1 "$c" "$size rows | $3 | $c callers | cold"
                bench 1 "$c" "$size rows | $3 | $c callers | warm"
            done
        done
        ram_sample=$(docker stats --no-stream --format '{{.Name}} {{.MemUsage}}' "$cap"); echo "ram at $size: $ram_sample" | tee -a "$out/latency.txt"
    done
    [[ ${ONLY_SIZES:-} != 1 ]] || return 0
    set_size 4 6g; restart_cap
    say "100 versions of 10,000 rows (the table then holds $((have + 1000000)) rows)"
    for v in $(seq 2 101); do cap_fill "$v" 1 10000; done
    csql -q -c "VACUUM ANALYZE snippets"
    write_query 2; set_size 1 4g; restart_cap
    for c in $callers; do bench 2 "$c" "10000-row version among $((have + 1000000)) rows | 1_CU | $c callers | warm"; done
    set_size 0.25 1g; restart_cap
    for c in $callers_small; do bench 2 "$c" "10000-row version among $((have + 1000000)) rows | 0.25_CU | $c callers | warm"; done
}

# The M4 gate for HNSW, on version 1 as it stands: build the partial expression index, then p95, recall against the exact scan.
hnsw() {
    say "hnsw: partial expression index on version 1's rows (the eval half of the gate is run by hand: docs/COSTS.md)"
    $dry && { echo "  would build an hnsw index on ((embedding::vector(1024))) WHERE vector_dims(embedding) = 1024, then time the queries and take top-50 recall"; return; }
    # The other 100 versions are dropped first: the index is built over the one big version, as in the gate's text. A parallel build
    # keeps the graph in shared memory, so the container is made again with a large /dev/shm.
    # HNSW_ROWS keeps only the first rows of it: a 1M-row graph of 1024-dimension vectors needs more than the 7 GB this container gets (the
    # build was OOM-killed after 13 minutes), so the measured gate runs on HNSW_ROWS=250000 with HNSW_MWM=2GB and HNSW_SHM=3g.
    csql -q -c "DELETE FROM snippets WHERE library_version_id > 1 OR position > ${HNSW_ROWS:-1000000}"
    CAP_SHM=${HNSW_SHM:-6g} cap_run; set_size 8 7g
    local started=$SECONDS
    csql -q -c "SET maintenance_work_mem = '${HNSW_MWM:-4GB}'; SET max_parallel_maintenance_workers = 6;
        CREATE INDEX snippets_embedding_hnsw ON snippets USING hnsw ((embedding::vector(1024)) vector_cosine_ops) WHERE vector_dims(embedding) = 1024"
    echo "hnsw build: $((SECONDS - started)) s, $(csql -c "SELECT pg_size_pretty(pg_relation_size('snippets_embedding_hnsw'))")" | tee -a "$out/latency.txt"
    HNSW=1 write_query 1
    set_size 1 4g; restart_cap
    local c
    for c in $callers; do bench 1 "$c" "HNSW | 1_CU | $c callers | warm"; done
    set_size 0.25 1g; restart_cap
    for c in $callers_small; do bench 1 "$c" "HNSW | 0.25_CU | $c callers | warm"; done
    csql -c "WITH r AS (SELECT i, v FROM cap_q WHERE i <= 50),
        exact AS (SELECT r.i, array_agg(x.id) AS ids FROM r CROSS JOIN LATERAL (
            SELECT id FROM snippets WHERE library_version_id = 1 ORDER BY embedding <=> r.v LIMIT 50) x GROUP BY r.i),
        approx AS (SELECT r.i, array_agg(x.id) AS ids FROM r CROSS JOIN LATERAL (
            SELECT id FROM snippets WHERE library_version_id = 1 AND vector_dims(embedding) = 1024 ORDER BY embedding::vector(1024) <=> r.v LIMIT 50) x GROUP BY r.i)
        SELECT 'top-50 recall over 50 queries: ' || round(avg((SELECT count(*) FROM unnest(e.ids) id WHERE id = ANY(a.ids))::numeric / 50), 3)
        FROM exact e JOIN approx a USING (i)" | tee -a "$out/latency.txt"
}

mode=${1:-}; shift || true
for arg in "$@"; do
    case $arg in
        --dry-run) dry=true ;;
        --hnsw) mode_hnsw=1 ;;
        *) die "unknown argument $arg" ;;
    esac
done
case $mode in
    index) index ;;
    storage) storage ;;
    ram) ram ;;
    latency) latency; [[ -z ${mode_hnsw:-} ]] || hnsw ;;
    hnsw) hnsw ;;
    *) die "usage: $0 index|storage|latency|hnsw|ram [--hnsw] [--dry-run]" ;;
esac
