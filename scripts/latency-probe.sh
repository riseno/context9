#!/usr/bin/env bash
# Where an uncached context request spends its time (docs/m7/LATENCY.md):
#
#   scripts/latency-probe.sh <base-url> <libraryId-file> [--cold]
#
# Asks GET /api/v2/context CALLS (30) times for each library in the file (one ID a line, `#` starts
# a comment), every query new so that no cache answers it, and prints p50, p95 and p99 of the
# `total` and of each phase of the `Server-Timing` header, and of curl's own time (`client`, which
# adds the network). --cold waits COLD_WAIT (900) seconds between calls to a library, so 30 calls
# take over seven hours; the libraries of one round are asked one after another, so list one library
# to have every call meet an idle database.
#
# It only reads. List served libraries: asking for another one would request its indexing, so the
# probe stops asking at the first answer that says a library is not served, prints what it has and
# exits 1. PAUSE (1.1) seconds between
# calls keeps within the anonymous 60 a minute; with CONTEXT9_API_KEY set the key is sent.
set -euo pipefail

usage="usage: scripts/latency-probe.sh <base-url> <libraryId-file> [--cold]"
[[ $# -eq 2 || ($# -eq 3 && $3 == --cold) ]] || { echo "$usage" >&2; exit 2; }
base=${1%/}
libraries=()
while read -r id _ || [[ -n $id ]]; do
    [[ -z $id || $id == \#* ]] || libraries+=("$id")
done <"$2"
[[ ${#libraries[@]} -gt 0 ]] || { echo "latency-probe: no library ID in $2" >&2; exit 2; }
cold=${3:-}
calls=${CALLS:-30}
pause=${PAUSE:-1.1}
cold_wait=${COLD_WAIT:-900}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

questions=(
    "how do I configure logging"
    "create a custom error handler"
    "set a timeout for a request"
    "read environment variables"
    "write a unit test for a handler"
    "validate user input"
    "stream a large response"
    "add middleware"
    "connect to a database"
    "upgrade from the previous version"
)

# One `library status phase milliseconds` line per timing of each call, in $tmp/timings.
ask() {
    local library=$1 n=$2 status seconds
    # The last word is new in every call, so neither the answer nor the query vector is cached;
    # with its dash, full text reads it as "not this word", which leaves the matches as they were.
    local query="${questions[n % ${#questions[@]}]} -probe$$t${EPOCHSECONDS:-$(date +%s)}n$n"
    read -r status seconds < <(
        printf '%s' "${CONTEXT9_API_KEY:+header = \"Authorization: Bearer $CONTEXT9_API_KEY\"}" |
            curl -sS -K - -G --max-time 60 -D "$tmp/headers" -o "$tmp/body" -w '%{http_code} %{time_total}\n' \
                --data-urlencode "libraryId=$library" --data-urlencode "query=$query" "$base/api/v2/context" ||
            echo "000 0"
    )
    echo "$library $status" >>"$tmp/statuses"
    if [[ $status == 202 || $status == 404 ]]; then
        echo "latency-probe: $library is not served ($status); stopping" >&2
        stopped=1
    fi
    [[ $status == 200 ]] || return 0
    ! grep -qi '^x-context9-degraded:' "$tmp/headers" || echo "$library" >>"$tmp/degraded"
    ! grep -q 'ranked by full text alone' "$tmp/body" || echo "$library" >>"$tmp/busy"
    awk -v library="$library" -v client="$seconds" '
        tolower($1) == "server-timing:" {
            sub(/^[^:]*: */, ""); sub(/\r$/, "")
            count = split($0, parts, /, */)
            for (i = 1; i <= count; i++) { split(parts[i], timing, /;dur=/); print library, timing[1], timing[2] }
        }
        END { print library, "client", client * 1000 }' "$tmp/headers" >>"$tmp/timings"
}

: >"$tmp/timings"
: >"$tmp/statuses"
: >"$tmp/degraded"
: >"$tmp/busy"
stopped=
for ((n = 0; n < calls; n++)); do
    [[ -z $cold || $n -eq 0 ]] || sleep "$cold_wait"
    for library in "${libraries[@]}"; do
        ask "$library" "$n"
        [[ -z $stopped ]] || break 2
        [[ -n $cold ]] || sleep "$pause"
    done
done

# The nearest-rank percentiles of a library's phase, in milliseconds.
row() {
    awk -v library="$1" -v phase="$2" '$1 == library && $2 == phase { print $3 }' "$tmp/timings" | sort -n |
        awk -v phase="$2" '
            function rank(p,  at) { at = int(NR * p / 100); if (at < NR * p / 100) at++; return value[at] }
            { value[NR] = $1 }
            END { if (NR) printf "| %s | %d | %.0f | %.0f | %.0f |\n", phase, NR, rank(50), rank(95), rank(99) }'
}

for library in "${libraries[@]}"; do
    statuses=$(awk -v library="$library" '$1 == library { print $2 }' "$tmp/statuses" | sort | uniq -c |
        awk '{ printf "%s%s x %s", (NR > 1 ? ", " : ""), $2, $1 }')
    echo
    echo "### $library${cold:+ (cold)}"
    echo "statuses: $statuses; degraded: $(grep -cxF "$library" "$tmp/degraded" || true);" \
        "ranked while busy: $(grep -cxF "$library" "$tmp/busy" || true)"
    echo
    echo "| phase | n | p50 ms | p95 ms | p99 ms |"
    echo "| --- | --- | --- | --- | --- |"
    for phase in total cache embed sql rank client; do
        row "$library" "$phase"
    done
done
[[ -z $stopped ]] || exit 1
