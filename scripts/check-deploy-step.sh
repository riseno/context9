#!/usr/bin/env bash
# Checks the Laravel Cloud deploy command, `context9-server migrate --force`, against a scratch
# database on the test Postgres: a first run migrates, a second does nothing, and a database where a
# migration cannot run makes it exit non-zero (Cloud then cancels the rollout). Drops the database
# afterwards. CONTEXT9_BIN is the binary; CONTEXT9_PG_CONTAINER and CONTEXT9_PG_PORT name the test
# Postgres (default: context9-m6-test-pg on 55490).
set -euo pipefail

bin=${CONTEXT9_BIN:-context9-server}
pg=${CONTEXT9_PG_CONTAINER:-context9-m6-test-pg}
db=context9_buildcheck
url=postgres://postgres:password@127.0.0.1:${CONTEXT9_PG_PORT:-55490}/$db
psql() { docker exec "$pg" psql -U postgres -v ON_ERROR_STOP=1 -q "$@"; }
deploy() { DATABASE_URL=$url APP_ENV=production "$bin" migrate --force; }
trap 'psql -c "DROP DATABASE IF EXISTS $db" >/dev/null' EXIT

psql -c "DROP DATABASE IF EXISTS $db" -c "CREATE DATABASE $db"
first=$(deploy 2>&1 | tail -1)
echo "first run:  $first"
second=$(deploy 2>&1 | tail -1)
echo "second run: $second"
[[ $first == *"migrations ran"* && $second == *"No pending migrations"* ]] || { echo "unexpected output" >&2; exit 1; }

# A migration whose table exists already, as if another process had made it, cannot run.
psql -d "$db" -c "DELETE FROM migrations WHERE migration LIKE '%create_api_keys'"
if deploy >/dev/null 2>&1; then
    echo "a failing migration exited 0" >&2
    exit 1
fi
echo "a failing migration: exit non-zero, as Cloud needs"
