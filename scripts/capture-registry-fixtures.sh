#!/bin/sh
# Records trimmed package registry answers into tests/fixtures/registry/, as context9bot asks for
# them. Values stay real; each answer is cut to the fields context9 reads.
set -eu
cd "$(dirname "$0")/.."
out=tests/fixtures/registry
mkdir -p "$out"

get() { curl -sS -m 30 -A context9bot/0.1 "$1"; }

get https://registry.npmjs.org/pino/latest | jq '{name, version, repository, homepage}' > "$out/npm.json"
get https://pypi.org/pypi/itsdangerous/json |
    jq '{info: (.info | {name, version, home_page, project_urls})}' > "$out/pypi.json"
get https://crates.io/api/v1/crates/serde |
    jq '{crate: (.crate | {name, max_version, repository, homepage, documentation})}' > "$out/crates.json"
get https://repo.packagist.org/p2/monolog/monolog.json |
    jq '{packages: (.packages | map_values(.[:1] | map({name, version, source, homepage})))}' > "$out/packagist.json"
get https://rubygems.org/api/v1/gems/rails.json |
    jq '{name, version, homepage_uri, source_code_uri, bug_tracker_uri, documentation_uri}' > "$out/rubygems.json"
get https://proxy.golang.org/github.com/gin-gonic/gin/@latest | jq '{Version, Time, Origin}' > "$out/go.json"

# GitHub search (taken only for an exact name with enough stars) and Maven Central, whose search
# often times out: retry by hand when it does.
get 'https://api.github.com/search/repositories?q=itsdangerous+in:name&sort=stars&per_page=5' |
    jq '{total_count, items: [.items[] | {full_name, name, html_url, stargazers_count, fork, archived}]}' \
        > "$out/github_search.json"
get 'https://search.maven.org/solrsearch/select?q=a:junit&rows=20&wt=json' |
    jq '{response: {numFound: .response.numFound, docs: [.response.docs[] | {id, g, a, latestVersion}]}}' \
        > "$out/maven_search.json"
get https://repo1.maven.org/maven2/junit/junit/maven-metadata.xml | sed -n '1,/<\/release>/p' > "$out/maven_metadata.xml"
get https://repo1.maven.org/maven2/junit/junit/4.13.2/junit-4.13.2.pom | sed -n '1,/<\/scm>/p' > "$out/maven_pom.xml"
