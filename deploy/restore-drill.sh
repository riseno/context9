#!/usr/bin/env bash
# Restores an encrypted backup (deploy/backup.sh) into a throwaway Postgres and proves it serves:
#
#   deploy/restore-drill.sh <object-or-file> <private-key-file>
#   deploy/restore-drill.sh --selftest
#
# <object-or-file> is a file on this machine, or an object name in the bucket named by
# BACKUP_S3_ENDPOINT, BACKUP_S3_BUCKET, BACKUP_S3_ACCESS_KEY_ID, BACKUP_S3_SECRET_ACCESS_KEY (and
# BACKUP_S3_REGION). It fetches and decrypts the dump, restores it into pgvector/pgvector:pg17 in
# the container context9-drill-drill-pg on 127.0.0.1:$DRILL_DB_PORT, runs `migrate:status`, counts the
# rows of the three main tables, boots context9-server on $DRILL_HTTP_PORT against the restored
# database and answers one query-docs for the biggest library; then it removes the container.
#
# $CONTEXT9_BIN is the server binary (default: context9-server on the PATH). Needs docker, gpg and
# curl. Never uses ports 5432, 55461, 55462 or 55470.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
bin=${CONTEXT9_BIN:-context9-server}
db_port=${DRILL_DB_PORT:-55471}
http_port=${DRILL_HTTP_PORT:-18171}
drill=context9-drill-drill-pg
scratch=${DRILL_DIR:-${TMPDIR:-/tmp}/context9-restore-drill}

die() { echo "restore-drill: $*" >&2; exit 1; }
sql() { docker exec "$drill" psql -U postgres -d context9_restore -Atc "$1"; }

restore() {
    local object=$1 key_file=$2 started=$SECONDS
    [[ -f $key_file ]] || die "no private key file $key_file"
    mkdir -p "$scratch"
    local work
    server_pid=""
    work=$(mktemp -d "$scratch/drill.XXXXXX")
    trap 'trap - EXIT; [[ -z $server_pid ]] || kill "$server_pid" 2>/dev/null || true; docker rm -f '"$drill"' >/dev/null 2>&1 || true; rm -rf '"$work" EXIT

    echo "1. fetch and decrypt"
    if [[ -f $object ]]; then
        cp "$object" "$work/dump.gpg"
    else
        printf 'user = "%s:%s"\n' "$BACKUP_S3_ACCESS_KEY_ID" "$BACKUP_S3_SECRET_ACCESS_KEY" >"$work/curl.conf"
        curl --silent --show-error --fail --config "$work/curl.conf" \
            --aws-sigv4 "aws:amz:${BACKUP_S3_REGION:-auto}:s3" -H "x-amz-content-sha256: UNSIGNED-PAYLOAD" \
            -o "$work/dump.gpg" "$BACKUP_S3_ENDPOINT/$BACKUP_S3_BUCKET/$object"
    fi
    export GNUPGHOME=$work/gnupg
    mkdir -m 700 "$GNUPGHOME"
    gpg --batch --quiet --import "$key_file" 2>/dev/null
    gpg --batch --quiet --yes --output "$work/dump" --decrypt "$work/dump.gpg"

    echo "2. restore into $drill on 127.0.0.1:$db_port"
    docker rm -f "$drill" >/dev/null 2>&1 || true
    docker run -d --name "$drill" -e POSTGRES_PASSWORD=password -p "127.0.0.1:$db_port:5432" \
        pgvector/pgvector:pg17 >/dev/null
    until docker exec "$drill" pg_isready -U postgres -q 2>/dev/null; do sleep 1; done
    sleep 2
    docker exec "$drill" createdb -U postgres context9_restore
    docker cp "$work/dump" "$drill:/restore.dump"
    docker exec "$drill" pg_restore -U postgres -d context9_restore --no-owner --exit-on-error /restore.dump

    echo "3. migrations and rows"
    local url=postgres://postgres:password@127.0.0.1:$db_port/context9_restore
    local pending
    pending=$(DATABASE_URL=$url APP_ENV=local "$bin" migrate:status | tail -n +2 | grep -vc ' ran$' || true)
    [[ $pending == 0 ]] || die "$pending migration(s) are not run in the restored database"
    local libraries versions snippets
    libraries=$(sql "SELECT count(*) FROM libraries")
    versions=$(sql "SELECT count(*) FROM library_versions")
    snippets=$(sql "SELECT count(*) FROM snippets")

    echo "4. boot the server and ask for the biggest library"
    local biggest
    biggest=$(sql "SELECT l.slug FROM libraries l JOIN library_versions v ON v.library_id = l.id JOIN snippets s ON s.library_version_id = v.id GROUP BY l.slug ORDER BY count(*) DESC, l.slug LIMIT 1")
    [[ -n $biggest ]] || die "the restored database has no snippets"
    (
        # An unreachable embedder: the answer comes from full text, which needs no provider.
        export DATABASE_URL=$url APP_ENV=local APP_KEY
        APP_KEY=$("$bin" key:generate --show)
        export SERVER_HOST=127.0.0.1 SERVER_PORT=$http_port QUEUE_CONNECTION=database ONDEMAND_ENABLED=false
        export EMBEDDINGS_URL=http://127.0.0.1:9/v1 EMBEDDINGS_QUERY_TIMEOUT_SECONDS=2
        exec "$bin" >"$work/server.log" 2>&1
    ) &
    server_pid=$!
    until curl --silent --fail "http://127.0.0.1:$http_port/up" >/dev/null 2>&1; do
        kill -0 "$server_pid" 2>/dev/null || { tail -5 "$work/server.log" >&2; die "the server did not start"; }
        sleep 1
    done
    local answer
    answer=$(curl --silent --fail --get "http://127.0.0.1:$http_port/api/v2/context" \
        --data-urlencode "libraryId=$biggest" --data-urlencode "query=how do I get started")
    [[ -n $answer ]] || die "query-docs for $biggest answered nothing"

    echo "restore-drill: ok in $((SECONDS - started)) s: libraries=$libraries versions=$versions snippets=$snippets; query-docs for $biggest answered ${#answer} bytes"
    echo "$libraries $versions $snippets" >"${DRILL_COUNTS_FILE:-/dev/null}"
}

# The source database, an S3 server (Versity's gateway: quay.io's MinIO did not pull) and a keypair, all throwaway, then backup.sh and the drill
# on its object, then a comparison of the counts.
selftest() {
    local dir=$scratch/selftest
    names=(context9-drill-s3 context9-drill-backup-src-pg)
    net=context9-drill-backup-net
    local s3_port=55480 src_port=55481
    mkdir -p "$dir"
    cleanup() {
        trap - EXIT
        docker rm -f "${names[@]}" >/dev/null 2>&1 || true
        docker network rm "$net" >/dev/null 2>&1 || true
    }
    trap cleanup EXIT
    docker rm -f "${names[@]}" >/dev/null 2>&1 || true
    docker network rm "$net" >/dev/null 2>&1 || true
    rm -rf "${dir:?}"/*; docker network create "$net" >/dev/null

    echo "selftest: keypair, an S3 server and the source database"
    export GNUPGHOME=$dir/gnupg
    mkdir -m 700 "$GNUPGHOME"
    gpg --batch --quiet --passphrase '' --quick-generate-key "context9 drill <drill@example.invalid>" default default never 2>/dev/null
    gpg --batch --armor --export >"$dir/public.asc"
    gpg --batch --armor --export-secret-keys >"$dir/private.asc"
    unset GNUPGHOME

    local s3_user=drill-user s3_secret region=us-east-1
    s3_secret=$(openssl rand -hex 16)
    docker run -d --name context9-drill-s3 --network "$net" -p "127.0.0.1:$s3_port:7070" \
        -v /data ghcr.io/versity/versitygw --access "$s3_user" --secret "$s3_secret" posix /data >/dev/null
    docker run -d --name context9-drill-backup-src-pg --network "$net" -p "127.0.0.1:$src_port:5432" \
        -e POSTGRES_PASSWORD=password -e POSTGRES_DB=context9 pgvector/pgvector:pg17 >/dev/null
    until docker exec context9-drill-backup-src-pg pg_isready -U postgres -d context9 -q 2>/dev/null; do sleep 1; done
    sleep 2
    printf 'user = "%s:%s"\n' "$s3_user" "$s3_secret" >"$dir/curl.conf"
    until curl --silent --fail --config "$dir/curl.conf" --aws-sigv4 "aws:amz:$region:s3" \
        -H "x-amz-content-sha256: UNSIGNED-PAYLOAD" -X PUT "http://127.0.0.1:$s3_port/backups" >/dev/null; do sleep 1; done

    echo "selftest: fixture rows"
    local src_url=postgres://postgres:password@127.0.0.1:$src_port/context9
    DATABASE_URL=$src_url APP_ENV=local "$bin" migrate --force >/dev/null
    docker exec -i context9-drill-backup-src-pg psql -U postgres -d context9 -q -v ON_ERROR_STOP=1 <<'SQL'
INSERT INTO libraries (id, slug, kind, title, description, repo_url, state, origin, found_via, created_at, updated_at)
SELECT n, '/acme/lib' || n, 'git', 'lib' || n, 'A fixture library', 'https://github.com/acme/lib' || n,
       'active', 'operator', 'operator', now(), now()
FROM generate_series(1, 2) n;
INSERT INTO library_versions (id, library_id, label, git_ref, is_default, state, generation, total_snippets, total_tokens,
                              embedding_space, created_at, updated_at)
SELECT n, 1 + n % 2, 'v' || n, 'v' || n, n <= 2, 'finalized', 1, 0, 0, 'nomic-embed-text', now(), now()
FROM generate_series(1, 3) n;
INSERT INTO documents (id, library_version_id, generation, path, kind, content_hash, bytes, title)
SELECT n, n, 1, 'docs/guide.md', 'md', md5(n::text), 100, 'Guide' FROM generate_series(1, 3) n;
INSERT INTO snippets (library_version_id, document_id, generation, kind, title, description, content, source_url,
                      token_count, position, content_hash, embedding)
SELECT d, d, 1, 'info', 'How to get started ' || s, 'Routing, part ' || s,
       'Start the fixture by routing a request to a handler, step ' || s || ' of ' || d, 'https://example.test/' || d || '/' || s,
       12, s, md5(d || '-' || s),
       ('[' || array_to_string(array_fill((s % 7) / 10.0, ARRAY[768]), ',') || ']')::vector
FROM generate_series(1, 3) d, generate_series(1, 5 * d) s;
SQL
    local counts_source
    counts_source=$(docker exec context9-drill-backup-src-pg psql -U postgres -d context9 -Atc \
        "SELECT (SELECT count(*) FROM libraries) || ' ' || (SELECT count(*) FROM library_versions) || ' ' || (SELECT count(*) FROM snippets)")
    echo "selftest: source has $counts_source (libraries versions snippets)"
    [[ ${counts_source##* } -gt 0 ]] || die "the fixture has no snippets"

    echo "selftest: backup.sh to the S3 server"
    local out object
    out=$(docker run --rm --network "$net" -v "$here/backup.sh:/backup.sh:ro" \
        -e DATABASE_URL=postgres://postgres:password@context9-drill-backup-src-pg:5432/context9 \
        -e BACKUP_S3_ENDPOINT=http://context9-drill-s3:7070 -e BACKUP_S3_BUCKET=backups -e BACKUP_S3_REGION=$region \
        -e BACKUP_S3_ACCESS_KEY_ID="$s3_user" -e BACKUP_S3_SECRET_ACCESS_KEY="$s3_secret" \
        -e BACKUP_GPG_PUBLIC_KEY="$(cat "$dir/public.asc")" \
        context9:m5-backup-tools sh /backup.sh)
    echo "$out"
    object=$(sed -n 's/^backup: \([^,]*\),.*/\1/p' <<<"$out")
    [[ -n $object ]] || die "backup.sh printed no object name"
    grep -q "$s3_secret" <<<"$out" && die "backup.sh printed the secret key"

    echo "selftest: restore drill on $object"
    BACKUP_S3_ENDPOINT=http://127.0.0.1:$s3_port BACKUP_S3_BUCKET=backups BACKUP_S3_REGION=$region \
        BACKUP_S3_ACCESS_KEY_ID=$s3_user BACKUP_S3_SECRET_ACCESS_KEY=$s3_secret \
        DRILL_COUNTS_FILE=$dir/counts DRILL_DIR=$dir \
        "$0" "$object" "$dir/private.asc"
    local counts_restored
    counts_restored=$(<"$dir/counts")
    [[ $counts_source == "$counts_restored" ]] || die "counts differ: source $counts_source, restored $counts_restored"
    echo "selftest: ok, the restored counts equal the source's ($counts_restored)"
}

case ${1:-} in
    --selftest) selftest ;;
    "" | -*) die "usage: $0 <object-or-file> <private-key-file> | --selftest" ;;
    *) [[ $# -eq 2 ]] || die "usage: $0 <object-or-file> <private-key-file> | --selftest"; restore "$1" "$2" ;;
esac
