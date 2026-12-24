#!/usr/bin/env bash
# Records what on-demand resolution reads for each name into tests/fixtures/resolve/<name>/, for
# tests/eval_resolve_source.rs: every package registry's answer (npm.json, pypi.json, crates.json,
# rubygems.json, maven.json and the matching POM as pom.xml), cut to the fields context9 reads,
# and GitHub's record of every repository those answers name (github-<owner>-<name>.json). An
# answer other than 200 is an empty file with its status in a `.status` sibling. Packagist and the
# Go proxy are not asked: they have no package of a plain name.
#
#   scripts/record-resolve.sh click regex rspec
#
# A file already recorded is kept (a 403 or 429 is asked again), so a run stopped by GitHub's rate
# limit (60 requests an hour without GITHUB_TOKEN) can be repeated after the reset; with
# RECORD_GITHUB=0 only the registries are asked and the GitHub records still missing are listed.
# Prints the date the answers were taken.
set -euo pipefail
cd "$(dirname "$0")/.."
root=tests/fixtures/resolve

# The answer at $1, trimmed by the jq filter $2, into $3.
keep() {
    local url=$1 filter=$2 out=$3 code
    # A rate-limited answer is asked again.
    [ -e "$out" ] && ! grep -qsE '^(403|429)$' "$out.status" && return
    local header=()
    if [ -n "${GITHUB_TOKEN:-}" ] && [[ $url == https://api.github.com/* ]]; then
        header=(-H "Authorization: Bearer $GITHUB_TOKEN")
    fi
    # 000 when the server did not answer in time (Maven's search often does not).
    code=$(curl -sS -m 30 -L -A context9bot/0.1 ${header[@]+"${header[@]}"} -o "$out.part" -w '%{http_code}' "$url") ||
        code=000
    if [ "$code" = 200 ]; then
        jq "$filter" "$out.part" >"$out"
        rm -f "$out.part" "$out.status"
    else
        rm -f "$out.part"
        : >"$out"
        echo "$code" >"$out.status"
    fi
}

# The owner/name of each GitHub repository a registry answer names, in any of the forms
# `registry::clean_repo_url` reads (an URL, git@github.com:o/r, github:o/r, npm's bare o/r).
github_repos() {
    {
        grep -ohE 'github\.com[:/][A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+' "$@" | sed -E 's#^github\.com[:/]##'
        jq -r '.repository | if type == "object" then .url else . end // empty | select(type == "string")' \
            "$1" 2>/dev/null | sed -nE 's#^(github:)?([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)$#\2#p'
    } | sed -E 's#\.git$##; s#[.]+$##' | grep -vE '^(sponsors|orgs)/' | sort -fu
}

for name in "$@"; do
    dir=$root/$name
    mkdir -p "$dir"
    keep "https://registry.npmjs.org/$name/latest" '{name, version, repository, homepage}' "$dir/npm.json"
    keep "https://pypi.org/pypi/$name/json" '{info: (.info | {name, version, home_page, project_urls})}' "$dir/pypi.json"
    keep "https://crates.io/api/v1/crates/$name" '{crate: (.crate | {name, max_version, repository, homepage, documentation})}' "$dir/crates.json"
    keep "https://rubygems.org/api/v1/gems/$name.json" '{name, version, homepage_uri, source_code_uri, bug_tracker_uri, documentation_uri}' "$dir/rubygems.json"
    keep "https://search.maven.org/solrsearch/select?q=a:%22$name%22&rows=20&wt=json" '{response: {docs: [.response.docs[] | {id, g, a, latestVersion}]}}' "$dir/maven.json"
    # The POM of the artifact whose group is the name or ends with it, as `registry::maven` picks.
    pom=$(jq -r --arg n "$name" '.response.docs // [] | map(select(.a == $n and (.g == $n or (.g | endswith("." + $n)))))
        | first // empty | "\(.g | gsub("\\."; "/"))/\(.a)/\(.latestVersion)/\(.a)-\(.latestVersion).pom"' \
        "$dir/maven.json" 2>/dev/null || true)
    if [ -n "$pom" ] && [ ! -e "$dir/pom.xml" ]; then
        curl -sS -m 30 -A context9bot/0.1 "https://repo1.maven.org/maven2/$pom" | sed -n '1,/<\/scm>/p' >"$dir/pom.xml"
        echo "$pom" >"$dir/pom.path"
    fi
    files=("$dir"/npm.json "$dir"/pypi.json "$dir"/crates.json "$dir"/rubygems.json)
    [ -e "$dir/pom.xml" ] && files+=("$dir/pom.xml")
    for repo in $(github_repos "${files[@]}"); do
        record=$dir/github-$(echo "${repo/\//-}" | tr '[:upper:]' '[:lower:]').json
        if [ "${RECORD_GITHUB:-1}" = 0 ]; then
            [ -e "$record" ] || echo "missing: $record"
            continue
        fi
        keep "https://api.github.com/repos/$repo" \
            '{full_name, stargazers_count, archived, fork, default_branch, license: (.license | if . then {spdx_id} else null end)}' \
            "$record"
    done
done
date -u +"recorded %Y-%m-%d"
