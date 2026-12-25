#!/usr/bin/env bash
# Checks that deploy/compose.prod.yaml resolves with the example settings. It runs `config -q`
# only, and never starts anything.
set -euo pipefail
cd "$(dirname "$0")/.."
docker compose -p context9-m5-check -f deploy/compose.prod.yaml --env-file deploy/.env.production.example config -q
echo "check-compose: deploy/compose.prod.yaml resolves with deploy/.env.production.example"
