#!/usr/bin/env bash
# Runs a release image as production does (APP_ENV=production, APP_DEBUG=false, no SSR, no Vite dev
# server) beside a throwaway Postgres, and fails unless the web shell renders:
#
#   scripts/image-smoke.sh <image> <port>      e.g. scripts/image-smoke.sh context9 18092
#
# `GET /` is an HTML page with its built assets, `GET /nope` the 404 Error page (JSON to a client
# that asks for JSON), `GET /up` a 200. The server answers on 127.0.0.1:<port>. Its containers,
# `$SMOKE_NAME-pg` and `$SMOKE_NAME-app` (default `context9-smoke`), and their network are removed
# on exit.
set -euo pipefail

usage="usage: scripts/image-smoke.sh <image> <port>"
image=${1:?$usage}
port=${2:?$usage}
name=${SMOKE_NAME:-context9-smoke}
url=http://127.0.0.1:$port
body=$(mktemp)
headers=$(mktemp)

cleanup() {
    docker rm -f "$name-app" "$name-pg" >/dev/null 2>&1 || true
    docker network rm "$name" >/dev/null 2>&1 || true
    rm -f "$body" "$headers"
}
trap cleanup EXIT

fail() {
    echo "image-smoke: $*" >&2
    exit 1
}

wait_for() {
    local what=$1
    shift
    for _ in $(seq 60); do
        "$@" >/dev/null 2>&1 && return
        sleep 1
    done
    fail "$what is not up after 60 s"
}

# check <what> <status> <content-type prefix> <text the body holds> <curl arguments...>
check() {
    local what=$1 status=$2 type=$3 text=$4 got
    shift 4
    got=$(curl -sS -D "$headers" -o "$body" -w '%{http_code} %{content_type}' "$@")
    if [[ $got != "$status $type"* ]] || ! grep -qF -- "$text" "$body"; then
        fail "$what: expected $status $type with '$text' in the body, got $got: $(head -c 500 "$body")"
    fi
    echo "ok  $what ($got)"
}

docker network create "$name" >/dev/null
docker run -d --name "$name-pg" --network "$name" \
    -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9 pgvector/pgvector:pg17 >/dev/null
# Over TCP: during initdb the server listens on its socket only, then restarts.
wait_for Postgres docker exec "$name-pg" pg_isready -h 127.0.0.1 -U postgres

env=(
    -e APP_ENV=production -e APP_DEBUG=false -e INERTIA_SSR=false
    -e "APP_KEY=base64:$(openssl rand -base64 32)" -e "APP_URL=$url"
    -e "DATABASE_URL=postgres://postgres:password@$name-pg:5432/context9"
    -e SERVER_HOST=0.0.0.0 -e SERVER_PORT=8000
)
docker run --rm --network "$name" "${env[@]}" "$image" migrate --force >/dev/null
docker run -d --name "$name-app" --network "$name" -p "127.0.0.1:$port:8000" "${env[@]}" "$image" >/dev/null
wait_for "the server" curl -fsS "$url/up"

check "GET / renders the page" 200 text/html '<div id="app"' -H 'Accept: text/html' "$url/"
grep -qi '^content-security-policy:' "$headers" || fail "GET / sends no Content-Security-Policy"
script=$(grep -o '/build/assets/app-[A-Za-z0-9_-]*\.js' "$body" | head -n 1) ||
    fail "GET / links no built script: is public/build in the image?"
check "GET $script" 200 "" "" "$url$script"
check "GET /fonts/instrument-sans.woff2" 200 "" "" "$url/fonts/instrument-sans.woff2"
check "GET /nope renders the Error page" 404 text/html '"component":"Error"' -H 'Accept: text/html' "$url/nope"
check "GET /nope as JSON" 404 application/json '{"message":"Not Found"}' -H 'Accept: application/json' "$url/nope"
check "GET /up" 200 "" "" "$url/up"
echo "image-smoke: $image renders the web shell"
