#!/bin/sh
# An encrypted dump of the database, put in an S3-compatible bucket (Cloudflare R2, Backblaze B2,
# MinIO). `context9-server backup:run` feeds this file to `sh -s`; run by hand it does the same.
# Needs only what Laravel Cloud's Rust image has: pg_dump (not older than the server), gpg, curl.
#
# Reads DATABASE_URL and BACKUP_S3_ENDPOINT, BACKUP_S3_BUCKET, BACKUP_S3_ACCESS_KEY_ID,
# BACKUP_S3_SECRET_ACCESS_KEY, BACKUP_GPG_PUBLIC_KEY (armoured) and, optionally, BACKUP_S3_REGION
# (default `auto`). Prints the object's name, its bytes and the seconds taken, never a secret.
# Retention is the bucket's lifecycle rule: nothing here lists or deletes objects.
set -eu
umask 077

for name in DATABASE_URL BACKUP_S3_ENDPOINT BACKUP_S3_BUCKET BACKUP_S3_ACCESS_KEY_ID \
    BACKUP_S3_SECRET_ACCESS_KEY BACKUP_GPG_PUBLIC_KEY; do
    eval "value=\${$name:-}"
    [ -n "$value" ] || { echo "backup: $name is not set" >&2; exit 2; }
done

work=$(mktemp -d "${TMPDIR:-/tmp}/context9-backup.XXXXXX")
trap 'rm -rf "$work"' EXIT
started=$(date +%s)
object="context9-$(date -u +%Y%m%dT%H%M%SZ).dump.gpg"

export GNUPGHOME="$work/gnupg"
mkdir -m 700 "$GNUPGHOME"
printf '%s\n' "$BACKUP_GPG_PUBLIC_KEY" | gpg --batch --quiet --import 2>/dev/null
fingerprint=$(gpg --batch --with-colons --list-keys | awk -F: '$1 == "fpr" { print $10; exit }')
[ -n "$fingerprint" ] || { echo "backup: BACKUP_GPG_PUBLIC_KEY holds no key" >&2; exit 2; }

# pg_dump writes into a pipe that gpg encrypts as it comes, so the disk holds the encrypted dump
# once, not the dump and its copy. The dump has no seek table then; pg_restore reads it in order.
mkfifo "$work/pipe"
gpg --batch --quiet --yes --trust-model always -z 0 --recipient "$fingerprint" \
    --output "$work/dump.gpg" --encrypt "$work/pipe" &
encrypting=$!
# What a restore rebuilds on its own is left out: the cache, sessions and queued jobs.
if ! pg_dump -Fc --no-owner --no-sync --exclude-table-data=cache --exclude-table-data=cache_locks \
    --exclude-table-data=sessions --exclude-table-data=jobs --file "$work/pipe" "$DATABASE_URL"; then
    wait "$encrypting" || true
    exit 1
fi
wait "$encrypting"

# The credentials go in a file, not on the command line, where `ps` would show them.
printf 'user = "%s:%s"\n' "$BACKUP_S3_ACCESS_KEY_ID" "$BACKUP_S3_SECRET_ACCESS_KEY" > "$work/curl.conf"
curl --silent --show-error --fail --config "$work/curl.conf" \
    --aws-sigv4 "aws:amz:${BACKUP_S3_REGION:-auto}:s3" \
    -H "x-amz-content-sha256: UNSIGNED-PAYLOAD" \
    -T "$work/dump.gpg" "$BACKUP_S3_ENDPOINT/$BACKUP_S3_BUCKET/$object"

bytes=$(wc -c < "$work/dump.gpg" | tr -d ' ')
echo "backup: $object, $bytes bytes, $(( $(date +%s) - started )) s"
