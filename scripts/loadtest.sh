#!/usr/bin/env bash
# Loads the query routes with oha in Docker and writes each scenario's row into the "Results"
# table of docs/m5/LOADTEST.md (the method is there):
#
#   scripts/loadtest.sh <scenario>...    warm, cold, embedder-stalled, flood, or all
#
# The load containers join NETWORK and send to TARGET as they see it. Through Task 23's edge proxy
# (the only way `flood` sees many networks, as the proxy appends each container's address to
# X-Forwarded-For), e.g. NETWORK=<the rehearsal network> TARGET=https://context9.localtest.me
# CONNECT_TO=context9.localtest.me:443:edge:443; against a local server, TARGET=
# http://host.docker.internal:<port> on the default bridge.
#
#   LIBRARY       a served library (default /pinojs/pino), WORDS the words its queries are made of
#   REQUESTS      per scenario (default 1000), CONCURRENCY connections (default 32)
#   FLOOD_SOURCES load containers in `flood` (default 8) of FLOOD_CONCURRENCY connections (default
#                 16, so 128 in all, past the in-flight gate's 64), FLOOD_SECONDS how long (default 60)
#   EMBEDDINGS_CONTAINER   paused during `embedder-stalled`, which is skipped without it
#   METRICS_TOKEN the hit rate comes from GET /metrics (context9_cache_total) when it is set
#   SAMPLE        requests per scenario a curl sampler sends beside oha, for the degraded header
#   OUT           raw results (default $SCRATCH/context9-m5-loadtest)
set -euo pipefail
cd "$(dirname "$0")/.."

usage="usage: scripts/loadtest.sh <warm|cold|embedder-stalled|flood|all>..."
[ $# -gt 0 ] || { echo "$usage" >&2; exit 2; }
target=${TARGET:?set TARGET, the base URL the load containers reach}
network=${NETWORK:-bridge}
library=${LIBRARY:-/pinojs/pino}
read -r -a words <<<"${WORDS:-logger child level transport serializer redact stream destination format hooks}"
requests=${REQUESTS:-1000}
concurrency=${CONCURRENCY:-32}
sources=${FLOOD_SOURCES:-8}
flood_concurrency=${FLOOD_CONCURRENCY:-16}
flood_seconds=${FLOOD_SECONDS:-60}
sample=${SAMPLE:-100}
out=${OUT:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m5-loadtest}
doc=docs/m5/LOADTEST.md
oha_image=ghcr.io/hatoo/oha:1.17.0
curl_image=curlimages/curl:8.11.1
source_box=context9-m5-loadtest-source
mkdir -p "$out"

connect=()
[ -n "${CONNECT_TO:-}" ] && connect=(--connect-to "$CONNECT_TO")
context="$target/api/v2/context?libraryId=$library&query="

cleanup() {
    [ -n "${EMBEDDINGS_CONTAINER:-}" ] && docker unpause "$EMBEDDINGS_CONTAINER" >/dev/null 2>&1 || true
    docker rm -f "$source_box" >/dev/null 2>&1 || true
}
trap cleanup EXIT

# load <name> <docker run options...> -- <oha arguments...>: its JSON summary in $out/<name>.json.
load() {
    local name=$1 docker_args=()
    shift
    while [ "$1" != -- ]; do docker_args+=("$1"); shift; done
    shift
    docker run --rm "${docker_args[@]}" -v "$out:/out" "$oha_image" \
        --no-tui --insecure ${connect[@]+"${connect[@]}"} --output-format json -o "/out/$name.json" "$@"
}

# The 50 distinct queries `warm` repeats, as URLs, in $out/warm-urls.txt.
warm_urls() {
    local w1 w2 n=0
    : >"$out/warm-urls.txt"
    for w1 in "${words[@]}"; do
        for w2 in "${words[@]}"; do
            [ $n -lt 50 ] && [ "$w1" != "$w2" ] || continue
            echo "${context}${w1}%20${w2}" >>"$out/warm-urls.txt"
            n=$((n + 1))
        done
    done
}

# A query nobody asked before: real words, so full text matches it too, and a random number.
fresh_url() { echo "${context}${words[RANDOM % ${#words[@]}]}%20$RANDOM$RANDOM"; }

# sampler <name> <urls file>: a curl loop beside the load, counting statuses and degraded answers
# in $out/<name>-sample.txt (one "status degraded-header" line per request).
sampler() {
    docker run --rm --network "$network" -v "$out:/out" --entrypoint sh "$curl_image" -c '
        i=0
        while [ $i -lt "$1" ]; do
            url=$(sed -n "$((i % $(wc -l < "$2") + 1))p" "$2")
            curl -sk $3 -o /dev/null -D - "$url" | awk -v ORS=" " "NR == 1 { print \$2 } tolower(\$1) == \"x-context9-degraded:\" { print \$2 }" | tr -d "\r"
            echo
            i=$((i + 1))
        done >"/out/$4-sample.txt"' sh "$sample" "/out/$2" "${CONNECT_TO:+--connect-to $CONNECT_TO}" "$1"
}

# The response cache's hits and misses so far, from /metrics; "" without METRICS_TOKEN.
cache_counts() {
    [ -n "${METRICS_TOKEN:-}" ] || return 0
    docker run --rm --network "$network" "$curl_image" -sk ${connect[@]+"${connect[@]}"} \
        -H "Authorization: Bearer $METRICS_TOKEN" "$target/metrics" |
        awk '/^context9_cache_total\{result="hit"\}/ { hit = $2 } /^context9_cache_total\{result="miss"\}/ { miss = $2 }
             END { print hit + 0, miss + 0 }'
}

# row <scenario> <hits/misses before> <oha JSON>...: the scenario's results row, written to the doc.
row() {
    local scenario=$1 before=$2 rate=n/a line
    shift 2
    if [ -n "$before" ]; then
        rate=$(echo "$before $(cache_counts)" | awk '{ h = $3 - $1; m = $4 - $2; printf (h + m) ? "%.0f%%" : "n/a", 100 * h / (h + m) }')
    fi
    line=$(jq -rs --arg scenario "$scenario" --arg rate "$rate" --arg degraded "$(degraded "$scenario")" '
        def ms: . * 1000 | round;
        (map(.statusCodeDistribution) | reduce .[] as $d ({}; reduce ($d | to_entries[]) as $e (.; .[$e.key] += $e.value))) as $statuses
        | "| \($scenario) | \(map(.summary.requestsPerSec) | add | round) | \($rate) | "
          + "\(map(.latencyPercentiles.p50 // 0) | max | ms) | \(map(.latencyPercentiles.p95 // 0) | max | ms) | \(map(.latencyPercentiles.p99 // 0) | max | ms) | "
          + "\($statuses | to_entries | map("\(.key): \(.value)") | join(", ")) | \($degraded) |"' "$@")
    echo "$line" | tee -a "$out/results.md"
    awk -v key="| $scenario |" -v line="$line" 'index($0, key) == 1 { print line; next } { print }' "$doc" >"$doc.tmp"
    mv "$doc.tmp" "$doc"
}

# "<degraded> of <sampled>" from the scenario's sampler.
degraded() {
    local file="$out/$1-sample.txt"
    [ -s "$file" ] || { echo "not sampled"; return; }
    awk 'NF { n++ } $2 == "lexical" { d++ } END { printf "%d of %d", d, n }' "$file"
}

warm() {
    warm_urls
    local before; before=$(cache_counts)
    sampler warm warm-urls.txt &
    load warm --network "$network" -- -n "$requests" -c "$concurrency" --urls-from-file /out/warm-urls.txt
    wait
    row warm "$before" "$out/warm.json"
}

# cold <scenario>: every query distinct.
cold() {
    local scenario=${1:-cold} before
    for _ in $(seq "$sample"); do fresh_url; done >"$out/$scenario-urls.txt"
    before=$(cache_counts)
    sampler "$scenario" "$scenario-urls.txt" &
    load "$scenario" --network "$network" -- -n "$requests" -c "$concurrency" \
        --rand-regex-url "${context//\?/\\?}($(IFS='|'; echo "${words[*]}"))%20[0-9]{10}"
    wait
    row "$scenario" "$before" "$out/$scenario.json"
}

embedder_stalled() {
    [ -n "${EMBEDDINGS_CONTAINER:-}" ] || { echo "embedder-stalled: set EMBEDDINGS_CONTAINER; skipped" >&2; return; }
    docker pause "$EMBEDDINGS_CONTAINER" >/dev/null
    cold embedder-stalled
    docker unpause "$EMBEDDINGS_CONTAINER" >/dev/null
}

# Anonymous floods of the warm queries: from one address that forges a different X-Forwarded-For
# in each of its processes (one network, one quota, if the forged entries do not count), then from
# FLOOD_SOURCES containers, each its own network.
flood() {
    warm_urls
    docker run -d --name "$source_box" --network "$network" --entrypoint sleep "$curl_image" 3600 >/dev/null
    local i files=()
    for i in $(seq "$sources"); do
        load "flood-one-$i" --network "container:$source_box" -- -z "${flood_seconds}s" -c "$flood_concurrency" \
            -H "X-Forwarded-For: 198.51.100.$i" --urls-from-file /out/warm-urls.txt &
        files+=("$out/flood-one-$i.json")
    done
    wait
    row flood-one "" "${files[@]}"
    docker rm -f "$source_box" >/dev/null
    files=()
    for i in $(seq "$sources"); do
        load "flood-many-$i" --network "$network" -- -z "${flood_seconds}s" -c "$flood_concurrency" \
            --urls-from-file /out/warm-urls.txt &
        files+=("$out/flood-many-$i.json")
    done
    wait
    row flood-many "" "${files[@]}"
}

[ "$*" = all ] && set -- warm cold embedder-stalled flood
for scenario in "$@"; do
    case $scenario in
        warm) warm ;;
        cold) cold ;;
        embedder-stalled) embedder_stalled ;;
        flood) flood ;;
        *) echo "$usage" >&2; exit 2 ;;
    esac
done
