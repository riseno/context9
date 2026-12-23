#!/usr/bin/env bash
# The M3 demo (docs/DEMO.md): starts Postgres and Ollama with Docker Compose, indexes
# pallets/itsdangerous at its default branch and at tag 2.1.2, asks it through MCP with an exact
# version, a range and no version, shows a refresh that finds nothing to do, runs the upstream
# Context7 MCP client against the API, asks that client for markupsafe, which nobody added, until
# the worker has indexed it, and leaves the server, the queue worker and the scheduler running
# (scripts/stack.sh), the server on DEMO_PORT (8091).
# Prints Markdown, so `scripts/demo.sh | tee transcript.md` reads as a transcript.
set -euo pipefail
cd "$(dirname "$0")/.."

port="${DEMO_PORT:-8091}"
base="http://127.0.0.1:$port"
library=/pallets/itsdangerous
tag=2.1.2
question="How do I sign a value that expires after a while?"
upstream_client=@upstash/context7-mcp@4.9.19
unknown=/pallets/markupsafe
unknown_name=markupsafe
unknown_question="How do I escape a string for HTML?"

step() { printf '\n## %s\n\n' "$*"; }
# Runs a command and prints it with its output in a console block.
run() {
    local status=0
    printf '```console\n$ %s\n' "$*"
    "$@" 2>&1 || status=$?
    printf '```\n'
    return "$status"
}
sql() { docker compose exec -T postgres psql -U postgres -d context9 -v ON_ERROR_STOP=1 "$@"; }
versions_table() {
    printf '```console\n$ psql: the versions of %s and their index runs\n' "$library"
    sql -c "SELECT v.label, v.generation, left(v.commit_sha, 12) AS commit, v.total_snippets AS snippets,
                   (SELECT count(*) FROM index_runs r WHERE r.library_version_id = v.id) AS runs,
                   to_char(v.indexed_at, 'HH24:MI:SS') AS indexed, to_char(v.checked_at, 'HH24:MI:SS') AS checked
            FROM library_versions v JOIN libraries l ON l.id = v.library_id
            WHERE l.slug = '$library' ORDER BY v.is_default DESC, v.label"
    printf '```\n'
}
# `tools/call` on context9's own MCP endpoint; prints the text it answers.
mcp() {
    curl -fsS "$base/mcp" -H 'content-type: application/json' -H 'accept: application/json, text/event-stream' \
        -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"$1\",\"arguments\":$2}}" |
        jq -r '.result.content[0].text'
}
# The version whose commit the answer's first `Source:` link is pinned to.
answered_by() {
    local sha
    sha=$(grep -m1 -o '/blob/[0-9a-f]\{40\}/' <<<"$1" | cut -d/ -f3 || true)
    sql -At -c "SELECT v.label || ' (commit ' || left(v.commit_sha, 12) || ')'
                FROM library_versions v JOIN libraries l ON l.id = v.library_id
                WHERE l.slug = '$library' AND v.commit_sha = '$sha'"
}
ask() {
    local arguments answer
    arguments=$(jq -cn --arg id "$library" --arg q "$question" --arg v "${1:-}" \
        '{libraryId: $id, query: $q} + (if $v == "" then {} else {version: $v} end)')
    printf '```console\n$ query-docs %s\n' "$arguments"
    answer=$(mcp query-docs "$arguments")
    head -n 14 <<<"$answer"
    printf '…\n```\n\nAnswered by **%s**. ' "$(answered_by "$answer")"
    if [ -z "${1:-}" ]; then
        echo 'No version was asked for, so the default answers, and the JSON form carries no `version` object.'
        return
    fi
    printf 'The same request to `/api/v2/context?type=json` says `"version": %s`.\n' \
        "$(curl -fsS -G "$base/api/v2/context" --data-urlencode "libraryId=$library" --data-urlencode "query=$question" \
            --data-urlencode "version=$1" --data-urlencode type=json | jq -c .version)"
}
served() {
    [ "$(sql -At -c "SELECT count(*) FROM library_versions v JOIN libraries l ON l.id = v.library_id
                      WHERE l.slug = '$library' AND v.label = '$1' AND v.generation > 0")" -gt 0 ]
}

step "Prerequisites"
run docker compose version
run git --version
run cargo --version
run node --version

step "Environment and services"
[ -f .env ] || cp .env.example .env
target=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)
bin="$target/debug/context9-server"
echo "Building the server (the first build takes several minutes)."
run cargo build --quiet --bin context9-server
grep -q '^APP_KEY=.' .env || "$bin" key:generate
run docker compose up -d --wait
if docker compose exec -T embeddings ollama list | grep -q "^${EMBEDDINGS_MODEL:-nomic-embed-text}"; then
    echo "The embedding model is already pulled."
else
    run scripts/pull-embedding-model.sh
fi
run "$bin" migrate

step "Index $library at its default branch and at tag $tag"
if served latest; then
    echo "latest is already indexed."
else
    run "$bin" library:add pallets/itsdangerous --sync || run "$bin" library:reindex "$library" --sync
fi
if served "$tag"; then
    echo "$tag is already indexed."
else
    run "$bin" library:version:add "$library" "$tag" --sync ||
        { run "$bin" library:version:remove "$library" "$tag" && run "$bin" library:version:add "$library" "$tag" --sync; }
fi
versions_table
printf '```console\n$ psql: what each index run embedded, and how long it took\n'
sql -c "SELECT v.label, r.stats->'embedding'->>'embedded' AS embedded, r.stats->'embedding'->>'reused' AS reused,
               round(extract(epoch FROM r.finished_at - r.started_at)) AS seconds
        FROM index_runs r JOIN library_versions v ON v.id = r.library_version_id JOIN libraries l ON l.id = v.library_id
        WHERE l.slug = '$library' ORDER BY r.id"
printf '```\n'

step "Start the server, the queue worker and the scheduler on port $port"
if curl -fsS "$base/up" >/dev/null 2>&1; then
    echo "A server is already answering on $base."
    run scripts/stack.sh status
else
    SERVER_PORT=$port ONDEMAND_ENABLED=true run scripts/stack.sh up
    for _ in $(seq 60); do curl -fsS "$base/up" >/dev/null 2>&1 && break; sleep 1; done
    curl -fsS "$base/up" >/dev/null || { cat storage/logs/server.log; exit 1; }
    echo "Serving $base (logs in storage/logs/{server,worker,scheduler}.log)."
fi
echo 'The worker and scheduler run beside the server, so queued libraries index without `--sync`.'

step "resolve-library-id over MCP ($base/mcp)"
printf '```console\n$ resolve-library-id {"libraryName":"itsdangerous","query":"%s"}\n' "$question"
mcp resolve-library-id "$(jq -cn --arg q "$question" '{libraryName: "itsdangerous", query: $q}')"
printf '```\n\nThe versions besides `latest`, from `/api/v2/libs/search`: `%s`.\n' \
    "$(curl -fsS -G "$base/api/v2/libs/search" --data-urlencode libraryName=itsdangerous --data-urlencode "query=$question" |
        jq -c '.results[0].versions')"

step "query-docs with an exact version ($tag)"
ask "$tag"
step "query-docs with a range (^2.1)"
ask "^2.1"
step "query-docs with no version"
ask ""

step "A refresh that finds nothing new"
echo "Each version's ref is compared with \`git ls-remote\`; an unchanged one starts no run, clones nothing and embeds nothing."
versions_table
run "$bin" library:refresh "$library"
versions_table

step "The upstream Context7 MCP client ($upstream_client) against context9"
work=$(mktemp -d)
mkfifo "$work/in"
CONTEXT7_API_URL="$base/api" npx -y "$upstream_client" <"$work/in" >"$work/out" 2>"$work/err" &
client=$!
trap 'kill "$client" 2>/dev/null; rm -rf "$work"' EXIT
exec 3>"$work/in"
send() { printf '%s\n' "$1" >&3; }
reply() {
    for _ in $(seq 600); do
        grep -q "\"id\":$1[,}]" "$work/out" && { grep "\"id\":$1[,}]" "$work/out"; return; }
        sleep 0.2
    done
    cat "$work/err" >&2
    return 1
}
echo "Started with CONTEXT7_API_URL=$base/api, over stdio."
send '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"context9-demo","version":"1"}}}'
printf '```console\n$ initialize\n%s\n' "$(reply 1 | jq -c '.result.serverInfo | {name, version}')"
send '{"jsonrpc":"2.0","method":"notifications/initialized"}'
send '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
printf '$ tools/list\n%s\n' "$(reply 2 | jq -r '.result.tools[].name')"
send "$(jq -cn --arg q "$question" '{jsonrpc: "2.0", id: 3, method: "tools/call",
    params: {name: "resolve-library-id", arguments: {libraryName: "itsdangerous", query: $q}}}')"
printf '$ tools/call resolve-library-id\n%s\n' "$(reply 3 | jq -r '.result.content[0].text' | head -n 12)"
send "$(jq -cn --arg id "$library" --arg q "$question" '{jsonrpc: "2.0", id: 4, method: "tools/call",
    params: {name: "query-docs", arguments: {libraryId: $id, query: $q, version: "^2.1"}}}')"
printf '$ tools/call query-docs (version ^2.1)\n%s\n…\n```\n' "$(reply 4 | jq -r '.result.content[0].text' | head -n 8)"

step "A library nobody added ($unknown)"
echo "The stack runs with \`ONDEMAND_ENABLED=true\`: asked for a library it has never seen, context9 queues it and says so, and the worker indexes it while the agent asks again. The same upstream client asks."
if [ "$(sql -At -c "SELECT count(*) FROM libraries WHERE slug = '$unknown'")" -gt 0 ]; then
    run "$bin" library:remove "$unknown"
fi
call_id=4
# `tools/call` through the upstream client; sets `result` to the result object. Not called in
# `$(…)`, whose subshell would lose the next request ID.
call() {
    call_id=$((call_id + 1))
    send "$(jq -cn --argjson id "$call_id" --arg name "$1" --argjson arguments "$2" \
        '{jsonrpc: "2.0", id: $id, method: "tools/call", params: {name: $name, arguments: $arguments}}')"
    result=$(reply "$call_id" | jq -c .result)
}
# The client leaves `isError` out of a result that is not an error.
not_an_error() { jq -e '(.isError // false) == false' <<<"$1" >/dev/null; }
resolve_arguments=$(jq -cn --arg name "$unknown_name" --arg q "$unknown_question" '{libraryName: $name, query: $q}')
printf '```console\n$ tools/call resolve-library-id %s\n' "$resolve_arguments"
call resolve-library-id "$resolve_arguments"
listed=$result
jq -r '"isError: \(.isError // false)", .content[0].text' <<<"$listed" | awk '/^----------$/ { exit } { print }'
if ! not_an_error "$listed" || ! jq -r '.content[0].text' <<<"$listed" | grep -q -- "- Description: $unknown is being indexed"; then
    printf '```\n\nExpected %s listed as being indexed. A server started before this step may run without `ONDEMAND_ENABLED=true`: `scripts/stack.sh down`, then run the demo again.\n' "$unknown" >&2
    exit 1
fi
docs_arguments=$(jq -cn --arg id "$unknown" --arg q "$unknown_question" '{libraryId: $id, query: $q}')
printf '$ tools/call query-docs %s\n' "$docs_arguments"
call query-docs "$docs_arguments"
first=$result
jq -r '"isError: \(.isError // false)", .content[0].text' <<<"$first"
if ! not_an_error "$first" || ! grep -q 'being indexed' <<<"$first"; then
    printf '```\n\nExpected a "being indexed" answer from query-docs.\n' >&2
    exit 1
fi
printf '```\n\nThe same `query-docs` call every 15 seconds, printing only a changed answer:\n\n```console\n'
started=$SECONDS
last=""
while :; do
    call query-docs "$docs_arguments"
    answer=$(jq -r '.content[0].text' <<<"$result")
    grep -q '^Source: ' <<<"$answer" && break
    [ "$answer" = "$last" ] || printf '%3ds  %s\n' $((SECONDS - started)) "$answer"
    last=$answer
    if [ $((SECONDS - started)) -ge 300 ]; then
        printf '```\n\nNo snippets after 5 minutes; see storage/logs/worker.log.\n' >&2
        exit 1
    fi
    sleep 15
done
printf '%3ds  snippets; the first one:\n%s\n…\n```\n' $((SECONDS - started)) "$(head -n 3 <<<"$answer")"
printf '```console\n$ psql: the library the lookup added\n'
sql -c "SELECT l.slug, l.origin, l.state, l.license, v.generation, v.total_snippets AS snippets
        FROM libraries l JOIN library_versions v ON v.library_id = l.id AND v.is_default WHERE l.slug = '$unknown'"
printf '```\n'

step "Use it from Claude Code"
cat <<EOF
\`\`\`shell
claude mcp add --transport http context9 $base/mcp
claude mcp add context9-upstream -e CONTEXT7_API_URL=$base/api -- npx -y $upstream_client
\`\`\`

The server, the worker and the scheduler keep running on $base. Stop them with
\`scripts/stack.sh down\` and the services with \`docker compose down\`.
EOF
