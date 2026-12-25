#!/usr/bin/env bash
# Writes deploy/.env.production (or the file given) from deploy/.env.production.example, with
# APP_KEY, the Postgres password and the three tokens generated, readable by its owner only. It
# refuses to overwrite a file that exists. C9_HOST, the GitHub values and OPERATOR_GITHUB_IDS are
# left empty for you to fill in.
#
#   deploy/gen-secrets.sh [file]
#
# APP_KEY comes from the release image's `key:generate --show`, so build the image first
# (docs/ops/LARAVEL-CLOUD.md, "Self-host instead"), or point C9_SERVER at a context9-server binary.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
out=${1:-$here/.env.production}
read -ra server <<<"${C9_SERVER:-docker run --rm context9:selfhost}"

if [[ -e $out ]]; then
    echo "gen-secrets: $out exists and holds this box's secrets; delete it yourself to start over" >&2
    exit 1
fi

app_key=$("${server[@]}" key:generate --show)
if [[ $app_key != base64:* ]]; then
    echo "gen-secrets: \`${server[*]} key:generate --show\` printed no key" >&2
    exit 1
fi
random() { openssl rand -hex 32; }

umask 077
set -o noclobber
sed -e "s|^C9_HOST=.*|C9_HOST=|" \
    -e "s|^APP_KEY=.*|APP_KEY=$app_key|" \
    -e "s|^POSTGRES_PASSWORD=.*|POSTGRES_PASSWORD=$(random)|" \
    -e "s|^INGEST_ADMIN_TOKEN=.*|INGEST_ADMIN_TOKEN=$(random)|" \
    -e "s|^INGEST_WEBHOOK_SECRET=.*|INGEST_WEBHOOK_SECRET=$(random)|" \
    -e "s|^METRICS_TOKEN=.*|METRICS_TOKEN=$(random)|" \
    "$here/.env.production.example" >"$out"
echo "gen-secrets: wrote $out; fill in C9_HOST, the GitHub values and OPERATOR_GITHUB_IDS"
