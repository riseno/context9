#!/usr/bin/env bash
# Hostile traffic against the Cloud-like rehearsal stack (deploy/rehearse.sh up), one function per
# scenario, PASS or FAIL per line (docs/m5/REHEARSAL.md):
#
#   deploy/hostile.sh                      all 14, against https://context9.localtest.me:8443
#   deploy/hostile.sh 1 5 9                only those
#   deploy/hostile.sh --remote https://<domain>
#                                          the subset that is safe against a deployment: no
#                                          floods, no kills, no pausing, no database access
#
# It restarts the stack once with METRICS_TOKEN set, for the second run of check 4 and for check
# 8, and starts it again without at the end. Rate-limit and response-cache state is cleared at
# the start. Exits 1 when a check fails.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

export REHEARSAL_DIR=${REHEARSAL_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m5-rehearsal}
project=context9-m5-rehearsal
net=${project}_internal
tools=context9:m5-backup-tools
host=context9.localtest.me
remote=""
if [[ ${1:-} == --remote ]]; then
    remote=${2:?usage: deploy/hostile.sh --remote https://<domain>}
    shift 2
fi
if [[ -n $remote ]]; then
    base=$remote
    curl_args=(--silent --show-error --max-time 30)
else
    base=https://$host:8443
    curl_args=(--silent --show-error --insecure --max-time 60 --resolve "$host:8443:127.0.0.1")
fi

c() { curl "${curl_args[@]}" "$@"; }
code() { c -o /dev/null -w '%{http_code}' "$@"; }
psql() { docker exec -i "$project-postgres-1" psql -U postgres -d context9 -Atq "$@"; }
worker() { docker exec "$project-worker-1" context9-server "$@"; }
# curl from a container of its own on the stack's network, so the edge sees another address.
from_box() { docker run --rm --network "$net" "$tools" curl -sk --connect-to "$host:443:edge:443" "$@"; }

passed=0
failed=0
report() { # number PASS|FAIL|SKIP text
    printf '%s %s: %s\n' "$2" "$1" "$3"
    printf -v "outcome_$1" %s "$2"
    [[ $1 == *[ab] ]] && return # a half of check 4, which counts once, when both are in
    case $2 in PASS) passed=$((passed + 1)) ;; FAIL) failed=$((failed + 1)) ;; esac
}
check() { # number text, then the condition as a command
    local number=$1 text=$2
    shift 2
    if "$@"; then report "$number" PASS "$text"; else report "$number" FAIL "$text"; fi
}

search="$base/api/v2/libs/search?query=docs&libraryName="
context() { echo "$base/api/v2/context?libraryId=/chalk/chalk&query=$1"; }

mint_key() { # index [revoked]: prints a key the stack accepts, made as the account page makes one
    local index=$1 secret token hash user
    secret=$(openssl rand -hex 22 | head -c 43)
    token=ctx9sk-$secret
    hash=$(printf %s "$token" | shasum -a 256 | cut -d' ' -f1)
    user=$(psql -c "INSERT INTO users (github_id, login, github_created_at, created_at, updated_at)
                    VALUES ($((9000000 + index)), 'rehearsal-$index', '2020-01-01', now(), now()) RETURNING id" | head -1)
    psql -c "INSERT INTO api_keys (user_id, prefix, key_hash, revoked_at)
             VALUES ($user, '${secret:0:8}', '$hash', $([[ ${2:-} == revoked ]] && echo 'now()' || echo NULL))" >/dev/null
    echo "$token"
}

# A curl config of `count` requests, so one process reuses one connection: its options (headers,
# data) once, then a url for each.
config_of() { # count url-template(with @N@) [options lines]
    local i
    [[ -n ${3:-} ]] && printf '%b\n' "$3"
    for ((i = 1; i <= $1; i++)); do
        echo 'output = "/dev/null"'
        echo "url = \"${2//@N@/$i}\""
    done
}

# ---- 1. a forged X-Forwarded-For buys nothing
# What the bucket refills in that many seconds, rounded up.
allowance() { # seconds [rate per minute]
    echo $((($1 * ${2:-60} + 59) / 60))
}
# The counter went down for the answered requests, apart from the refill (and 1 for whole seconds).
# Below 59 whatever the time: a slow run's allowance would otherwise pass a counter that never moved.
counted_down() { # answered lowest elapsed-seconds
    [[ $1 -gt 0 && $2 -lt 59 && $2 -le $((60 - $1 + $(allowance "$3") + 1)) ]]
}
check_1() {
    local i status remaining lowest=60 answered=0 limited=0 total=100
    [[ -n $remote ]] && total=20
    local started=$SECONDS
    for ((i = 1; i <= total; i++)); do
        read -r status remaining < <(c -o /dev/null -D - -H "X-Forwarded-For: 9.9.$((i / 250)).$((i % 250))" "${search}chalk" |
            awk 'NR == 1 { s = $2 } tolower($1) == "x-ratelimit-remaining:" { r = $2 + 0 } END { print s, r + 0 }')
        if [[ $status == 200 ]]; then
            answered=$((answered + 1))
            [[ $remaining -lt $lowest ]] && lowest=$remaining
        else
            limited=$((limited + 1))
        fi
    done
    if [[ -n $remote ]]; then
        local elapsed=$((SECONDS - started)) slow=""
        [[ $((60 - answered + $(allowance "$elapsed") + 1)) -ge 59 ]] && slow="; too slow to tell: the refill covers what was counted, run it again"
        counted_down "$answered" "$lowest" "$elapsed" && report 1 PASS "$total requests under forged X-Forwarded-For: X-RateLimit-Remaining counted down for the caller (lowest $lowest, $answered answered, ${elapsed}s)" ||
            report 1 FAIL "the counter did not count down under forged X-Forwarded-For (lowest $lowest, $answered answered, ${elapsed}s$slow)"
        return
    fi
    # Two other addresses: boxes that live at once, as a finished box's address is the next one's.
    docker rm -f "$project-box-a" "$project-box-b" >/dev/null 2>&1
    docker run -d --name "$project-box-a" --network "$net" "$tools" sleep 120 >/dev/null
    docker run -d --name "$project-box-b" --network "$net" "$tools" sleep 120 >/dev/null
    local url="https://$host/api/v2/libs/search?query=docs&libraryName=chalk" a1 b1 a2
    remaining_of() { docker exec "$1" curl -sk --connect-to "$host:443:edge:443" -D - -o /dev/null "${@:2}" | awk 'tolower($1) == "x-ratelimit-remaining:" { print $2 + 0 }'; }
    a1=$(remaining_of "$project-box-a" "$url")
    b1=$(remaining_of "$project-box-b" -H "X-Forwarded-For: 9.9.9.9" "$url")
    a2=$(remaining_of "$project-box-a" "$url")
    docker rm -f "$project-box-a" "$project-box-b" >/dev/null 2>&1
    # 60 a minute is 1 a second, so a run of a few seconds is let a few more through.
    if [[ $answered -ge 60 && $answered -le 66 && $limited -ge 34 && $lowest -le 2 && $a1 == 59 && $b1 == 59 && $a2 == 58 ]]; then
        report 1 PASS "100 requests under forged X-Forwarded-For: $answered answered (the 60 a minute plus its refill), remaining down to $lowest, $limited got 429; two other addresses count apart (a: $a1 then $a2, b: $b1)"
    else
        report 1 FAIL "answered=$answered limited=$limited lowest=$lowest a1=$a1 b1=$b1 a2=$a2"
    fi
}

# ---- 2. the app is reachable only through the edge
check_2() {
    local app_ip direct bridge listening
    app_ip=$(docker inspect -f "{{(index .NetworkSettings.Networks \"$net\").IPAddress}}" "$project-app-1")
    direct=$(curl -s -o /dev/null --max-time 3 -w '%{http_code}' http://127.0.0.1:8080/up || true)
    bridge=$(docker run --rm --network bridge "$tools" curl -s -o /dev/null --max-time 3 -w '%{http_code}' "http://$app_ip:8080/up" || true)
    listening=$(lsof -nP -iTCP:8080 -sTCP:LISTEN 2>/dev/null | wc -l | tr -d ' ')
    [[ $direct == 000 && $bridge == 000 && $listening == 0 ]] &&
        report 2 PASS "127.0.0.1:8080 refuses, $app_ip:8080 is unreachable from another network, the host listens on nothing at 8080" ||
        report 2 FAIL "direct=$direct bridge=$bridge listening=$listening"
}

# ---- 3. only the edge publishes ports
check_3() {
    local published
    published=$(docker compose -p "$project" -f deploy/rehearsal/compose.yaml ps --format json 2>/dev/null |
        jq -rs '[.[] | select(any(.Publishers[]?; .PublishedPort > 0)) | .Service] | sort | join(",")')
    [[ $published == edge ]] && report 3 PASS "docker compose ps: only the edge publishes a port (127.0.0.1:8443)" ||
        report 3 FAIL "services publishing ports: ${published:-none}"
}

# ---- 4. /metrics: 404 without METRICS_TOKEN, 401 for a wrong token with one
check_4a() {
    local without
    without=$(code "$base/metrics")
    [[ $without == 404 ]] && report 4a PASS "/metrics answers 404 with METRICS_TOKEN unset" || report 4a FAIL "/metrics answered $without"
}
check_4b() {
    local token wrong right
    token=$(<"$REHEARSAL_DIR/metrics-token")
    wrong=$(code -H "Authorization: Bearer not-the-token-not-the-token-not-the-token" "$base/metrics")
    right=$(code -H "Authorization: Bearer $token" "$base/metrics")
    [[ $wrong == 401 && $right == 200 ]] && report 4b PASS "with METRICS_TOKEN set: a wrong token gets 401, the right one 200" ||
        report 4b FAIL "wrong=$wrong right=$right"
}

# ---- 5. the on-demand caps
check_5() {
    local i status statuses="" key spent=0 stopped_at=""
    psql -c "DELETE FROM cache" >/dev/null # check 1 emptied this network's anonymous bucket
    for ((i = 1; i <= 20; i++)); do
        status=$(code "${search}zz-hostile-$i")
        statuses+="$status "
    done
    local first_ten
    first_ten=$(echo "$statuses" | cut -d' ' -f1-10)
    local rest
    rest=$(echo "$statuses" | cut -d' ' -f11-)
    [[ $first_ten != *429* && $rest != *503* && $rest == *429* ]] || { report 5 FAIL "one network's lookups: $statuses"; return; }
    psql -c "DELETE FROM cache" >/dev/null
    for ((i = 1; i <= 31; i++)); do
        key=$(mint_key $((100 + i)))
        for n in 1 2; do
            status=$(code -H "Authorization: Bearer $key" "${search}zz-global-$i-$n")
            if [[ $status == 429 ]]; then
                stopped_at=${stopped_at:-$spent}
            else
                spent=$((spent + 1))
            fi
        done
    done
    [[ $stopped_at == 60 && $spent == 60 ]] &&
        report 5 PASS "one network: lookups 1-10 spent quota (503), 11-20 got 429; 31 keys: the global hourly cap stopped lookup 61 of 62 (80 distinct names were not sent: the anonymous 60 a minute would answer first)" ||
        report 5 FAIL "global cap: spent=$spent first stopped after=${stopped_at:-never}"
}

# ---- 6. an oversized repository, and the operator queue keeps moving
fixtures() {
    local dir=$REHEARSAL_DIR/fixtures
    [[ -d $dir/big/.git ]] && return
    rm -rf "$dir/big" "$dir/small"
    local repo=$dir/big v
    mkdir -p "$repo" "$dir/small"
    git -C "$repo" init -q -b main
    for v in 1 2 3 4 5 6 7 8 9; do
        printf '# Big v%s\n\nBig is a library of numbered sections, release %s.\n' "$v" "$v" >"$repo/README.md"
        git -C "$repo" add -A
        git -C "$repo" -c user.name=r -c user.email=r@example.invalid commit -q -m "v$v"
        git -C "$repo" tag "v$v"
    done
    python3 - "$repo" <<'PY'
import json, os, sys
root = sys.argv[1]
os.makedirs(f"{root}/docs")
for f in range(1990):
    with open(f"{root}/docs/part-{f:04}.md", "w") as out:
        for s in range(53):
            out.write(f"## Section {f}-{s}\n\nSection {s} of part {f} says what widget {f}-{s} does.\n\n")
json.dump({"projectTitle": "Big", "previousVersions": [{"tag": f"v{v}"} for v in range(1, 10)]}, open(f"{root}/context9.json", "w"))
PY
    git -C "$repo" add -A
    git -C "$repo" -c user.name=r -c user.email=r@example.invalid commit -q -m "the sections"
    git -C "$dir/small" init -q -b main
    printf '# Small\n\nSmall routes requests to handlers.\n\n```js\nsmall.route("/", handler);\n```\n' >"$dir/small/README.md"
    git -C "$dir/small" add -A
    git -C "$dir/small" -c user.name=r -c user.email=r@example.invalid commit -q -m small
}
check_6() {
    fixtures
    worker library:remove /acme/big >/dev/null 2>&1
    worker library:add acme/small --url file:///fixtures/small --sync >/dev/null 2>&1 || true
    local started finished state error moved=0 small_before small_after
    small_before=$(psql -c "SELECT coalesce(max(v.indexed_at)::text, '') FROM library_versions v JOIN libraries l ON l.id = v.library_id WHERE l.slug = '/acme/small'")
    started=$(date +%s)
    worker library:add acme/big --url file:///fixtures/big >/dev/null 2>&1
    sleep 3
    worker library:reindex /acme/small >/dev/null 2>&1
    local waited=0
    while [[ $waited -lt 180 ]]; do
        state=$(psql -c "SELECT v.state FROM library_versions v JOIN libraries l ON l.id = v.library_id WHERE l.slug = '/acme/big' AND v.is_default")
        small_after=$(psql -c "SELECT coalesce(max(v.indexed_at)::text, '') FROM library_versions v JOIN libraries l ON l.id = v.library_id WHERE l.slug = '/acme/small'")
        [[ $small_after != "$small_before" && $moved == 0 ]] && moved=$(($(date +%s) - started))
        [[ ( $state == error || $state == finalized ) && $moved != 0 ]] && break
        sleep 3
        waited=$((waited + 3))
    done
    finished=$(($(date +%s) - started))
    error=$(psql -c "SELECT left(v.error, 120) FROM library_versions v JOIN libraries l ON l.id = v.library_id WHERE l.slug = '/acme/big' AND v.is_default")
    [[ $state == error && $error == *"over the limit"* && $moved -gt 0 ]] &&
        report 6 PASS "the 105,470-section repository with 9 previous versions ended in ${finished}s: failed: $error; the small library's reindex finished after ${moved}s, while it ran" ||
        report 6 FAIL "state=$state error=$error elapsed=${finished}s small_reindexed_after=${moved:-never}s"
}

# ---- 7. oversized bodies
# The app answers 413 before it has read the body and closes the connection; an edge that is still
# sending the body can then answer 502 for itself (about 1 in 12 through the rehearsal's nginx), so
# each path is tried up to 5 times through the edge, and the app is also asked directly.
check_7() {
    local body=$REHEARSAL_DIR/body-10mb endpoint status tries seen="" direct="n/a" failed=0
    [[ -n $remote ]] && body=$(mktemp) && head -c 10485760 /dev/zero >"$body"
    [[ -f $body ]] || head -c 10485760 /dev/zero >"$body"
    for endpoint in /mcp /api/v2/feedback /submit; do
        status=""
        for tries in 1 2 3 4 5; do
            status=$(code -X POST -H 'content-type: application/json' --data-binary "@$body" "$base$endpoint")
            [[ $status == 413 ]] && break
        done
        seen+="$endpoint:$status/$tries "
        [[ $status == 413 ]] || failed=1
    done
    if [[ -z $remote ]]; then
        direct=$(docker run --rm --network "$net" -v "$body:/body:ro" "$tools" sh -c 'for p in /mcp /api/v2/feedback /submit; do curl -s -o /dev/null -w "%{http_code} " -X POST -H "content-type: application/json" --data-binary @/body http://app:8080$p; done')
        [[ $direct == "413 413 413 " ]] || failed=1
    fi
    [[ $failed == 0 ]] && report 7 PASS "a 10 MB body to /mcp, /api/v2/feedback and /submit: 413 through the edge (status/tries: $seen) and 413 from the app directly ($direct); the edge limits nothing under 500 MB" ||
        report 7 FAIL "through the edge (status/tries): $seen; directly: $direct"
    [[ -n $remote ]] && rm -f "$body"
}

# ---- 8. the cache: one embedding, the rest hits
metric() { c -H "Authorization: Bearer $(<"$REHEARSAL_DIR/metrics-token")" "$base/metrics" | awk -v name="$1" '$1 == name { print $2 }'; }
check_8() {
    local q key_a key_b embeds_before embeds_after hits_before hits_after unique ok_http ok_mcp
    unique=$(openssl rand -hex 4)
    q="how%20do%20i%20style%20text%20$unique"
    key_a=$(mint_key 301)
    key_b=$(mint_key 302)
    c -H "Authorization: Bearer $key_a" -o /dev/null "$(context "$q")"
    embeds_before=$(metric 'context9_embed_seconds_count{kind="query"}')
    hits_before=$(metric 'context9_cache_total{result="hit"}')
    config_of 500 "$(context "$q")" "header = \"Authorization: Bearer $key_a\"" >"$REHEARSAL_DIR/cache-http.cfg"
    ok_http=$(c -K "$REHEARSAL_DIR/cache-http.cfg" -w '%{http_code}\n' | sort | uniq -c | tr -s ' ' | tr '\n' ',')
    local body plain
    plain="how do i style text $unique"
    body=$(jq -nc --arg q "$plain" '{jsonrpc: "2.0", id: 1, method: "tools/call", params: {name: "query-docs", arguments: {libraryId: "/chalk/chalk", query: $q}}}')
    config_of 500 "$base/mcp" "header = \"Authorization: Bearer $key_b\"\nheader = \"content-type: application/json\"\nheader = \"accept: application/json, text/event-stream\"\ndata = \"${body//\"/\\\"}\"" >"$REHEARSAL_DIR/cache-mcp.cfg"
    ok_mcp=$(c -K "$REHEARSAL_DIR/cache-mcp.cfg" -w '%{http_code}\n' | sort | uniq -c | tr -s ' ' | tr '\n' ',')
    embeds_after=$(metric 'context9_embed_seconds_count{kind="query"}')
    hits_after=$(metric 'context9_cache_total{result="hit"}')
    local embeds=$((embeds_after - embeds_before)) hits=$((hits_after - hits_before))
    [[ $embeds == 0 && $hits -ge 995 ]] &&
        report 8 PASS "1 warm-up, then 500 HTTP and 500 /mcp query-docs: no further embedding, $hits cache hits (HTTP: $ok_http MCP: $ok_mcp)" ||
        report 8 FAIL "embeddings after the warm-up: $embeds; cache hits: $hits (HTTP: $ok_http MCP: $ok_mcp)"
}

# ---- 9. the provider is down
check_9() {
    local key started elapsed headers status degraded ready home
    key=$(mint_key 401)
    docker pause "$project-embeddings-1" >/dev/null
    trap 'docker unpause "$project-embeddings-1" >/dev/null 2>&1' RETURN
    started=$(date +%s)
    headers=$(c -D - -o /dev/null -H "Authorization: Bearer $key" "$(context "chalk%20color%20text%20style%20$RANDOM")")
    elapsed=$(($(date +%s) - started))
    status=$(awk 'NR == 1 { print $2 }' <<<"$headers")
    degraded=$(awk 'tolower($1) == "x-context9-degraded:" { print $2 }' <<<"$headers" | tr -d '\r')
    for _ in $(seq 1 12); do
        ready=$(c "$base/ready")
        [[ $ready == *'"embedder"'* && $ready == *degraded* && $ready != *'"degraded":[]'* ]] && break
        sleep 3
    done
    home=$(code "$base/")
    [[ $status == 200 && $degraded == lexical && $elapsed -le 8 && $ready != *'"degraded":[]'* && $home == 200 ]] &&
        report 9 PASS "embeddings paused: context answered 200 with X-Context9-Degraded: lexical in ${elapsed}s, /ready says $(jq -rc '.degraded' <<<"$ready"), / renders" ||
        report 9 FAIL "status=$status degraded=$degraded elapsed=${elapsed}s ready=$ready home=$home"
}

# ---- 10. bad keys
check_10() {
    local revoked revoked_status malformed_status
    revoked=$(mint_key 501 revoked)
    revoked_status=$(code -H "Authorization: Bearer $revoked" "${search}chalk")
    malformed_status=$(code -H "Authorization: Bearer ctx9sk-not-a-real-key" "${search}chalk")
    [[ $revoked_status == 401 && $malformed_status == 401 ]] && report 10 PASS "a revoked key and a malformed ctx9sk- key both get 401" ||
        report 10 FAIL "revoked=$revoked_status malformed=$malformed_status"
}
check_10_remote() {
    local malformed_status
    malformed_status=$(code -H "Authorization: Bearer ctx9sk-not-a-real-key" "${search}chalk")
    [[ $malformed_status == 401 ]] && report 10 PASS "a malformed ctx9sk- key gets 401 (a revoked key needs the database: not tried remotely)" ||
        report 10 FAIL "malformed=$malformed_status"
}

# ---- 11. the keyed limit
check_11() {
    local key statuses first_600 answered first_limited started elapsed
    key=$(mint_key 601)
    config_of 700 "${search}chalk" "header = \"Authorization: Bearer $key\"" >"$REHEARSAL_DIR/keyed.cfg"
    started=$(date +%s)
    statuses=$(c -K "$REHEARSAL_DIR/keyed.cfg" -w '%{http_code}\n' | grep -v '^$')
    elapsed=$(($(date +%s) - started))
    first_600=$(head -600 <<<"$statuses" | grep -c '^200$')
    answered=$(grep -c '^200$' <<<"$statuses")
    first_limited=$(grep -n '^429$' <<<"$statuses" | head -1 | cut -d: -f1)
    # 600 a minute refills 10 a second, so a run of a few seconds is let that much more through.
    [[ $first_600 == 600 && -n $first_limited && $answered -le $((600 + 10 * (elapsed + 1))) ]] &&
        report 11 PASS "700 keyed requests in ${elapsed}s: the first 600 passed, then $answered in all (the limit plus ${elapsed}s of refill), and request $first_limited got the first 429" ||
        report 11 FAIL "of the first 600, $first_600 answered 200; $answered of 700 in ${elapsed}s; first 429 at ${first_limited:-never}"
}

# ---- 12. CSRF
check_12() {
    local headers status csrf
    headers=$(c -D - -o /dev/null -X POST -H 'content-type: application/x-www-form-urlencoded' --data 'name=probe' "$base/account/keys")
    status=$(awk 'NR == 1 { print $2 }' <<<"$headers")
    csrf=$(awk 'tolower($1) == "x-csrf-error:" { print $2 }' <<<"$headers" | tr -d '\r')
    [[ $status == 403 && $csrf == token-mismatch ]] && report 12 PASS "a POST to /account/keys without a CSRF token: 403, X-CSRF-Error: token-mismatch (laravel-rust 0.5 answers no 419)" ||
        report 12 FAIL "status=$status x-csrf-error=$csrf"
}

# ---- 13. kill -9 and the restart policy
check_13() {
    local before after started
    before=$(docker inspect -f '{{.RestartCount}}' "$project-app-1" "$project-worker-1" | tr '\n' ' ')
    for container in app worker; do
        docker exec "$project-$container-1" sh -c 'for p in /proc/[0-9]*; do read -r name <"$p/comm"; [ "$name" = context9-server ] && kill -9 "${p#/proc/}"; done'
    done
    started=$(date +%s)
    until [[ $(code "$base/ready") == 200 ]] && [[ $(docker inspect -f '{{.State.Running}}' "$project-worker-1") == true ]]; do
        [[ $(($(date +%s) - started)) -lt 60 ]] || break
        sleep 2
    done
    after=$(docker inspect -f '{{.RestartCount}}' "$project-app-1" "$project-worker-1" | tr '\n' ' ')
    [[ $(code "$base/ready") == 200 && $after != "$before" ]] &&
        report 13 PASS "app and worker killed with SIGKILL: restarted ($before-> $after), /ready 200 after $(($(date +%s) - started))s" ||
        report 13 FAIL "restart counts $before-> $after; /ready $(code "$base/ready")"
}

# ---- 14. a takedown during traffic
check_14() {
    local key first second cache_control after status
    key=$(mint_key 701)
    fixtures
    worker library:add acme/small --url file:///fixtures/small --sync >/dev/null 2>&1 || true
    local url="$base/api/v2/context?libraryId=/acme/small&query=route%20requests"
    first=$(c -D - -o /dev/null -H "Authorization: Bearer $key" "$url" | awk 'NR == 1 { print $2 }')
    second=$(c -D - -o /dev/null -H "Authorization: Bearer $key" "$url")
    cache_control=$(awk 'tolower($1) == "cache-control:" { $1 = ""; print substr($0, 2) }' <<<"$second" | tr -d '\r')
    # What the operator's takedown does to the rows (src/submissions/review.rs `withdraw`); the
    # route itself needs a GitHub session, which this stack cannot have (tests/moderation.rs).
    psql -c "UPDATE libraries SET state = 'disallowed' WHERE slug = '/acme/small';
             DELETE FROM documents WHERE library_version_id IN (SELECT v.id FROM library_versions v JOIN libraries l ON l.id = v.library_id WHERE l.slug = '/acme/small');
             UPDATE library_versions SET state = 'error', error = 'removed at its owner''s request' WHERE library_id = (SELECT id FROM libraries WHERE slug = '/acme/small')" >/dev/null
    status=$(c -D - -o /dev/null -H "Authorization: Bearer $key" "$url" | awk 'NR == 1 { print $2 }')
    after=$(c -D - -o /dev/null -H "Authorization: Bearer $key" "$url" | awk 'tolower($1) == "cache-control:" { $1 = ""; print substr($0, 2) }' | tr -d '\r')
    worker library:remove /acme/small >/dev/null 2>&1 || true
    [[ $first == 200 && $cache_control == "private, max-age=300" && $status != 200 ]] &&
        report 14 PASS "answered 200 with Cache-Control: $cache_control; after the takedown the next request got $status (not the cached answer, Cache-Control: ${after:-none})" ||
        report 14 FAIL "first=$first cache-control=$cache_control after-takedown=$status"
}

wait_ready() {
    local started
    started=$(date +%s)
    until [[ $(code "$base/ready") == 200 ]]; do
        [[ $(($(date +%s) - started)) -lt 90 ]] || { echo "the stack is not ready" >&2; return 1; }
        sleep 2
    done
}

[[ ${HOSTILE_SOURCE_ONLY:-} == 1 ]] && return # tests source the functions alone

selected=("$@")
wanted() { [[ ${#selected[@]} == 0 ]] || [[ " ${selected[*]} " == *" ${1%[ab]} "* ]]; }

if [[ -n $remote ]]; then
    echo "hostile.sh against $remote: the subset safe for a deployment (1, 4a, 7, 10, 12)"
    wanted 1 && check_1
    wanted 4 && check_4a && report 4 "$outcome_4a" "/metrics answers 404 with METRICS_TOKEN unset"
    wanted 7 && check_7
    wanted 10 && check_10_remote
    wanted 12 && check_12
    for n in 2 3 5 6 8 9 11 13 14; do
        wanted "$n" && report "$n" SKIP "needs the rehearsal stack (floods, kills, pauses or database access)"
    done
    echo "$passed passed, $failed failed"
    [[ $failed == 0 ]]
    exit
fi

wait_ready || exit 1
psql -c "DELETE FROM cache; DELETE FROM cache_locks; DELETE FROM users WHERE login LIKE 'rehearsal-%'" >/dev/null
for n in 1 2 3; do wanted "$n" && "check_$n"; done
wanted 4 && check_4a
for n in 5 6 7; do wanted "$n" && "check_$n"; done
for n in 9 10 11 12 14 13; do wanted "$n" && "check_$n"; done
if wanted 4 || wanted 8; then
    deploy/rehearse.sh up --metrics >/dev/null && wait_ready
    wanted 4 && check_4b
    wanted 8 && check_8
    deploy/rehearse.sh up >/dev/null && wait_ready
fi
psql -c "DELETE FROM users WHERE login LIKE 'rehearsal-%'" >/dev/null

if wanted 4; then
    if [[ ${outcome_4a:-} == PASS && ${outcome_4b:-} == PASS ]]; then report 4 PASS "/metrics: 404 unset, 401 for a wrong token, 200 for the right one"; else report 4 FAIL "4a=${outcome_4a:-} 4b=${outcome_4b:-}"; fi
fi
echo "$passed passed, $failed failed"
[[ $failed == 0 ]]
