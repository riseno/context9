#!/usr/bin/env bash
# Whether this checkout can be released as <tag>: `ok <tag>`, or one `STOP:` line and exit 1.
#   RELEASE_ALLOW_BRANCH=1  HEAD need not be on main (the rehearsal)
#   RELEASE_TAG_PUSHED=1    the tag was pushed already (the workflow): it must be at HEAD
set -euo pipefail

stop() {
    printf 'STOP: %s\n' "$*"
    exit 1
}

version_of() {
    sed -n 's/^version *= *"\([^"]*\)".*/\1/p' "$1" | head -n 1
}

[ $# -eq 1 ] || stop "usage: release-check.sh <tag>"
tag=$1
cd "$(git rev-parse --show-toplevel)"

version=$(version_of Cargo.toml)
[ "$tag" = "v$version" ] || stop "tag $tag is not v$version, the version in Cargo.toml"
for manifest in crates/*/Cargo.toml; do
    [ "$(version_of "$manifest")" = "$version" ] || stop "$manifest is not at version $version"
done

[ -z "$(git status --porcelain)" ] || stop "the tree is not clean"

if [ "${RELEASE_ALLOW_BRANCH:-}" != 1 ]; then
    git merge-base --is-ancestor HEAD refs/heads/main 2>/dev/null ||
        git merge-base --is-ancestor HEAD refs/remotes/origin/main 2>/dev/null ||
        stop "HEAD is not on main"
fi

if [ "${RELEASE_TAG_PUSHED:-}" = 1 ]; then
    [ "$(git rev-parse -q --verify "refs/tags/$tag^{commit}")" = "$(git rev-parse HEAD)" ] ||
        stop "tag $tag is not at HEAD"
elif git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    stop "tag $tag already exists"
fi

files=(database/migrations/*.rs)
counted=$(sed -n 's/.*(\([0-9][0-9]*\) on an empty database).*/\1/p' docs/ops/GO-LIVE.md)
[ "$counted" = "${#files[@]}" ] ||
    stop "docs/ops/GO-LIVE.md counts ${counted:-no} migrations, database/migrations holds ${#files[@]}"

printf 'ok %s\n' "$tag"
