#!/usr/bin/env bash
# Scans the history of a fresh clone (never the working copy): every branch and tag. Exits 1 on a
# gitleaks finding (in a change, a commit message or an annotated tag). Also prints who authored,
# committed and tagged, and counts what public-scan.sh's patterns match anywhere in history, which does not fail the scan.
#
#   scripts/history-scan.sh [--repo <path>] [--out <dir>]
#
# Reports go to <dir> (a new directory under $TMPDIR by default): gitleaks.json,
# gitleaks-messages.json and history-patterns.txt. Exit 2 means the scan did not run.
set -euo pipefail
usage() { echo "usage: history-scan.sh [--repo <path>] [--out <dir>]" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$here/.. out=
while (($#)); do
    case $1 in
        --repo) repo=${2:?} ;;
        --out) out=${2:?} ;;
        *) usage ;;
    esac
    shift 2
done
command -v gitleaks >/dev/null || { echo "history-scan.sh: gitleaks is not installed" >&2; exit 2; }
out=${out:-$(mktemp -d "${TMPDIR:-/tmp}/history-scan.XXXXXX")}
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/history-clone.XXXXXX")
trap 'rm -rf "$work"' EXIT
git clone -q --no-hardlinks -- "$repo" "$work/clone" || exit 2
cd "$work/clone"
# A committed .gitleaksignore would silence the findings it names.
rm -f .gitleaksignore

# --ignore-gitleaks-allow: a `gitleaks:allow` comment in some old commit excuses nothing.
gitleaks=(--config "$here/../.gitleaks.toml" --ignore-gitleaks-allow --redact --no-banner
    --verbose --exit-code 3 --report-format json)
found=0
check() {
    local status=0
    "$@" || status=$?
    case $status in
        0) ;;
        3) found=1 ;;
        *) echo "history-scan.sh: gitleaks failed ($status)" >&2; exit 2 ;;
    esac
}
# A finding carries its whole commit message, which --redact leaves as written.
blank_messages() {
    perl -MJSON::PP -0777 -i -e '
        my $json = JSON::PP->new->utf8->indent->space_after->canonical;
        my $findings = $json->decode(<>);
        $_->{Message} = "" for @$findings;
        print $json->encode($findings);
    ' "$1"
}
# gitleaks skips what a merge commit itself changes unless it is told to diff merges.
check gitleaks git "${gitleaks[@]}" --report-path "$out/gitleaks.json" \
    --log-opts="--full-history --all --diff-merges=first-parent" .
blank_messages "$out/gitleaks.json"

# One file for each commit message and annotated tag, so that a finding's path names it.
mkdir "$work/messages"
git log --all -z --format='%H%n%B' >"$work/log"
while IFS= read -r -d '' entry; do
    printf '%s' "${entry#*$'\n'}" >"$work/messages/${entry%%$'\n'*}"
done <"$work/log"
git for-each-ref --format='%(objecttype) %(refname:strip=2)' refs/tags >"$work/tags"
while read -r type tag; do
    [[ $type == tag ]] || continue
    mkdir -p "$(dirname "$work/messages/tags/$tag")"
    git cat-file tag "refs/tags/$tag" >"$work/messages/tags/$tag"
done <"$work/tags"
cd "$work"
check gitleaks dir "${gitleaks[@]}" --report-path "$out/gitleaks-messages.json" messages
blank_messages "$out/gitleaks-messages.json"
cd clone

for who in "Authors:%an <%ae>" "Committers:%cn <%ce>"; do
    printf '\n%s\n' "${who%%:*}:"
    git log --all --format="${who#*:}" | sort | uniq -c
done
printf '\nTaggers (annotated tags):\n'
git for-each-ref --format='%(taggername) %(taggeremail)' refs/tags | sed -n '/</p' | sort | uniq -c

status=0
"$here/public-scan.sh" --history >"$out/history-patterns.txt" || status=$?
((status <= 1)) || exit 2
printf '\npublic-scan patterns in history (not failed): %s lines\n' "$(wc -l <"$out/history-patterns.txt" | tr -d ' ')"
printf 'reports: %s\n' "$out"
exit $found
