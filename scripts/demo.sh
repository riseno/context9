#!/usr/bin/env bash
# Brings up the M1 stack and indexes one library: pinojs/pino (MIT, 18 Markdown files, about
# 460 snippets; embedding them takes about 7 minutes on a laptop CPU).
set -euo pipefail
cd "$(dirname "$0")/.."

[ -f .env ] || cp .env.example .env
grep -q '^APP_KEY=.' .env || cargo run --quiet -- key:generate
docker compose up -d --wait
scripts/pull-embedding-model.sh
cargo run --quiet -- migrate
cargo run --quiet -- library:add pinojs/pino --sync ||
    cargo run --quiet -- library:reindex /pinojs/pino --sync
docker compose exec -T postgres psql -U postgres -d context9 -c \
    "SELECT l.slug, v.label, v.state, v.generation, v.total_snippets, v.total_tokens
     FROM library_versions v JOIN libraries l ON l.id = v.library_id ORDER BY l.slug"
