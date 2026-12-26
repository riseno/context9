#!/usr/bin/env bash
# The Cloud-like rehearsal stack (deploy/rehearsal/compose.yaml, docs/m5/REHEARSAL.md).
#
#   deploy/rehearse.sh build            the images: context9:m5-cloudlike
#   deploy/rehearse.sh up [--metrics] [--loadtest]
#                                       start it; --metrics sets METRICS_TOKEN, as hostile check 4's
#                                       second run needs (without it `/metrics` answers 404);
#                                       --loadtest lifts the anonymous limit for scripts/loadtest.sh
#   deploy/rehearse.sh status           what runs
#   deploy/rehearse.sh down             stop and remove the containers and networks; the data stays
#
# The first `up` makes the data under REHEARSAL_DIR (default $SCRATCH/context9-m5-rehearsal):
# a clone of the eval corpus's Postgres and Ollama data (12 libraries, nomic 768, indexed before
# this milestone, so the deploy step migrates it), self-signed certificates, and rehearsal.env with
# random secrets. Every compose command carries `-p context9-m5-rehearsal`; the edge is the only
# service on 127.0.0.1:8443.
set -euo pipefail
cd "$(dirname "$0")/.."

export REHEARSAL_DIR=${REHEARSAL_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m5-rehearsal}
eval_data=${EVAL_DATA_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-eval-data}
image=context9:m5-cloudlike
compose=(docker compose -p context9-m5-rehearsal -f deploy/rehearsal/compose.yaml)

build() {
    docker buildx build --builder context9-m5-builder --load -t "$image" -f deploy/rehearsal/cloud-runtime.Dockerfile .
}

random() { openssl rand -hex 24; }

certificate() { # name subject
    openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=$2" -addext "subjectAltName=DNS:$2" \
        -keyout "$REHEARSAL_DIR/tls/$1.key" -out "$REHEARSAL_DIR/tls/$1.crt" 2>/dev/null
}

# Everything the first `up` makes once; each step is skipped when its output exists.
prepare() {
    mkdir -p "$REHEARSAL_DIR"/{tls,fixtures,backup}
    [[ -f $REHEARSAL_DIR/tls/edge.crt ]] || certificate edge context9.localtest.me
    [[ -f $REHEARSAL_DIR/tls/pg.crt ]] || certificate pg postgres
    if [[ ! -d $REHEARSAL_DIR/pg ]]; then
        [[ -d $eval_data/pg ]] || { echo "rehearse: no eval data at $eval_data (scripts/eval-stack.sh index makes it)" >&2; exit 1; }
        cp -cR "$eval_data/pg" "$REHEARSAL_DIR/pg"
        cp -cR "$eval_data/ollama" "$REHEARSAL_DIR/ollama"
    fi
    if [[ ! -f $REHEARSAL_DIR/rehearsal.env ]]; then
        local password
        password=$(random)
        (
            umask 077
            cat >"$REHEARSAL_DIR/rehearsal.env" <<ENV
APP_KEY=$(docker run --rm "$image" context9-server key:generate --show)
DATABASE_URL=postgres://postgres:$password@postgres:5432/context9?sslmode=require
INGEST_ADMIN_TOKEN=$(random)
INGEST_WEBHOOK_SECRET=$(random)
GITHUB_TOKEN=rehearsal-placeholder-not-a-token
GITHUB_CLIENT_ID=rehearsal-fake-client-id
GITHUB_CLIENT_SECRET=rehearsal-fake-client-secret
OPERATOR_GITHUB_IDS=4242
ENV
            echo "REHEARSAL_S3_SECRET=$(random)" >"$REHEARSAL_DIR/s3.env"
            random >"$REHEARSAL_DIR/metrics-token"
        )
        # The copied database has the example password and the eval's name; Cloud's has neither.
        "${compose[@]}" up -d --wait postgres
        "${compose[@]}" exec -T postgres psql -U postgres -d postgres -q \
            -c "ALTER ROLE postgres PASSWORD '$password'" -c "ALTER DATABASE context9_eval RENAME TO context9"
    fi
}

up() {
    [[ $(docker image inspect "$image" >/dev/null 2>&1; echo $?) == 0 ]] || build
    prepare
    set -a
    # shellcheck disable=SC1091
    . "$REHEARSAL_DIR/s3.env"
    set +a
    local flag
    for flag in "$@"; do
        case $flag in
            --metrics) REHEARSAL_METRICS_TOKEN=$(<"$REHEARSAL_DIR/metrics-token") && export REHEARSAL_METRICS_TOKEN ;;
            --loadtest) export REHEARSAL_LIMIT_ANON=1000000 ;;
            *) echo "rehearse: unknown flag $flag" >&2; exit 2 ;;
        esac
    done
    "${compose[@]}" up -d --wait
}

case ${1:-} in
    build) build ;;
    up) shift; up "$@" ;;
    status) "${compose[@]}" ps ;;
    down) "${compose[@]}" down --remove-orphans ;;
    *) echo "usage: $0 build|up [--metrics] [--loadtest]|status|down" >&2; exit 2 ;;
esac
