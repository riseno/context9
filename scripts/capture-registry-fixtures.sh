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

# popular.json: the review's 18 popular names, each also known by registries other than its own.
# Every registry's answer for each, the POM of a Maven match, and the GitHub record of every
# repository they name: 49 GitHub API requests, most of the 60 an hour allowed without a token.
# Answers already in $POPULAR_DIR (a scratch directory kept between runs) are not asked again.
names="attrs black click django express fastapi flask httpx markupsafe numpy pandas picocolors pydantic
    requests serde sinatra tokio tomli"
repos="aatifsyed/attrs alexeyraspopov/picocolors blinxen/tomli bpmason1/flask-rs bredele/attrs
    bvision/express byteShaft/requests cyx/requests databricks/click django/django egoist/tokio encode/httpx
    express-rs/express expressjs/express fastapi/fastapi fivetanley/pandas httpx-rs/httpx-rs hukkin/tomli
    JacksonTian/httpx jaradlight/flask joshcooper/flask killdream/Black mark-rushakoff/click npm/security-holder
    numpy/numpy nxpkg/fastapi pallets/click pallets/flask pandas-dev/pandas plusjade/black psf/black
    psf/requests pydantic/pydantic PyO3/rust-numpy PyO3/tokio python-attrs/attrs rossmacarthur/serde serde-rs/serde
    sinatra/sinatra SoonIter/picocolors_rs tensjs/numpy thestorefront/FastAPI tkambler/fastapi
    tokio-rs/tokio uggedal/click unshiftio/requests websperts/sinatra.js wojtekmach/attrs"
dir=${POPULAR_DIR:-$(mktemp -d)}
mkdir -p "$dir"
# The answer at $1 into $2, or `null` for any status but 200; redirects followed (a moved GitHub
# repository answers 301).
keep() {
    [ -s "$2" ] && return
    code=$(curl -sS -m 30 -L -A context9bot/0.1 -o "$2.part" -w '%{http_code}' "$1")
    if [ "$code" = 200 ]; then mv "$2.part" "$2"; else rm -f "$2.part" && echo null > "$2"; fi
}
for name in $names; do
    keep "https://registry.npmjs.org/$name/latest" "$dir/npm-$name.json"
    keep "https://pypi.org/pypi/$name/json" "$dir/pypi-$name.json"
    keep "https://crates.io/api/v1/crates/$name" "$dir/crates-$name.json"
    keep "https://rubygems.org/api/v1/gems/$name.json" "$dir/rubygems-$name.json"
    keep "https://search.maven.org/solrsearch/select?q=a:%22$name%22&rows=20&wt=json" "$dir/maven-$name.json"
    pom=$(jq -r --arg n "$name" '.response.docs // [] | map(select(.a == $n and (.g == $n or (.g | endswith("." + $n)))))
        | first // empty | "\(.g | gsub("\\."; "/"))/\(.a)/\(.latestVersion)/\(.a)-\(.latestVersion).pom"' \
        "$dir/maven-$name.json")
    if [ -n "$pom" ]; then
        keep "https://repo1.maven.org/maven2/$pom" "$dir/pom-$name.xml"
        echo "$pom" > "$dir/pom-$name.path"
    fi
done
for repo in $repos; do
    keep "https://api.github.com/repos/$repo" "$dir/github-$(echo "$repo" | tr / _).json"
done
trim() { jq "if . == null then null else $1 end" "$2"; }
{
    for name in $names; do
        jq -n --arg name "$name" \
            --argjson npm "$(trim '{name, version, repository, homepage}' "$dir/npm-$name.json")" \
            --argjson pypi "$(trim '{info: (.info | {name, version, home_page, project_urls})}' "$dir/pypi-$name.json")" \
            --argjson crates "$(trim '{crate: (.crate | {name, max_version, repository, homepage})}' "$dir/crates-$name.json")" \
            --argjson rubygems "$(trim '{name, version, homepage_uri, source_code_uri, bug_tracker_uri}' "$dir/rubygems-$name.json")" \
            --argjson maven "$(trim '{response: {docs: [.response.docs[] | {id, g, a, latestVersion}]}}' "$dir/maven-$name.json")" \
            '{answers: {($name): {npm: $npm, pypi: $pypi, crates: $crates, rubygems: $rubygems, maven: $maven}}}'
        if [ -s "$dir/pom-$name.path" ]; then
            jq -n --arg path "$(cat "$dir/pom-$name.path")" --arg pom "$(sed -n '1,/<\/scm>/p' "$dir/pom-$name.xml")" \
                '{poms: {($path): $pom}}'
        fi
    done
    for repo in $repos; do
        jq --arg repo "$repo" '{github: {($repo): (if . == null then null
            else {full_name, stargazers_count, archived, fork, license: (.license | if . then {spdx_id} else null end)} end)}}' \
            "$dir/github-$(echo "$repo" | tr / _).json"
    done
} | jq -s 'reduce .[] as $part ({}; . * $part)' > "$out/popular.json"
