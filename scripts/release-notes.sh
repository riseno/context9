#!/usr/bin/env bash
# Release notes in Markdown from the commit subjects after <previous-tag> (all of history when it
# is empty) up to <tag>, or up to HEAD while <tag> does not exist yet (a dry run).
# Commit text is data: it is only ever an argument of `printf '%s\n'`.
# A subject with an @name loses its own backticks and gets each name in a pair, so that publishing
# notifies nobody; backticks already there could otherwise close ours.
set -euo pipefail

[ $# -eq 2 ] || {
    echo "usage: release-notes.sh <previous-tag-or-empty> <tag>" >&2
    exit 2
}
previous=$1 tag=$2

end=$tag
git rev-parse -q --verify "refs/tags/$tag" >/dev/null || end=HEAD
range=${previous:+$previous..}$end
log=$(git log --no-merges --format='%h%x09%s' --end-of-options "$range")

features='' fixes='' docs='' other=''
conventional='^(feat|fix|docs)(\([^)]*\))?!?:'
mention='(^|[^A-Za-z0-9_])@[A-Za-z0-9]'
while IFS=$'\t' read -r sha subject; do
    [ -n "$sha" ] || continue
    if [[ $subject =~ $mention ]]; then
        subject=$(printf '%s\n' "${subject//\`/}" |
            sed -E 's#\\+@#@#g; s#(^|[^A-Za-z0-9_])@([A-Za-z0-9][A-Za-z0-9_/-]*)#\1`@\2`#g')
    fi
    line="- $subject ($sha)"$'\n'
    kind=''
    [[ $subject =~ $conventional ]] && kind=${BASH_REMATCH[1]}
    case $kind in
        feat) features+=$line ;;
        fix) fixes+=$line ;;
        docs) docs+=$line ;;
        *) other+=$line ;;
    esac
done <<<"$log"

section() {
    [ -z "$2" ] || printf '### %s\n\n%s\n' "$1" "$2"
}

printf '## %s\n\n' "$tag"
[ -n "$log" ] || printf 'No changes.\n\n'
section Features "$features"
section Fixes "$fixes"
section Docs "$docs"
section Other "$other"

# The web address of `origin`, without any credentials in it; a local path has none.
origin=$(git config remote.origin.url || true)
url=$(printf '%s\n' "$origin" |
    sed -nE 's#^(https?://|ssh://)([^/@]*@)?([^/:]+)(:[0-9]+)?/(.+)$#https://\3/\5#p; s#^[^/@]+@([^/:]+):(.+)$#https://\1/\2#p')
url=${url%.git}
if [ -z "$url" ]; then
    printf 'Full list: `git log %s`\n' "${previous:+$previous..}$tag"
elif [ -n "$previous" ]; then
    printf 'Full list: %s/compare/%s...%s\n' "$url" "$previous" "$tag"
else
    printf 'Full list: %s/commits/%s\n' "$url" "$tag"
fi
