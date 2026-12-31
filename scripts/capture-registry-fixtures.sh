#!/bin/sh
# Records trimmed package registry answers into tests/fixtures/registry/, as context9bot asks for
# them. Values stay real; each answer is cut to the fields context9 reads.
# With --feeds it records the release feeds into tests/fixtures/feeds/ and the ecosyste.ms ranking
# pages into tests/fixtures/discover/ instead.
set -eu
cd "$(dirname "$0")/.."

# One answer of each release feed, cut to whole records under 20 KB, with the header lines the
# adapters read beside those that have them.
feeds() {
    out=tests/fixtures/feeds
    tmp=$(mktemp -d)
    mkdir -p "$out" tests/fixtures/discover
    get() { curl -sS -m 90 -A context9bot/0.1 "$@"; }
    headers() { tr -d '\r' <"$1" | grep -iE '^(HTTP/|etag:|content-range:|content-length:)'; }
    xmlrpc() {
        get https://pypi.org/pypi -H 'Content-Type: text/xml' \
            --data "<?xml version=\"1.0\"?><methodCall><methodName>$1</methodName><params>$2</params></methodCall>"
    }

    # Without `since` the answer is a 400 that still carries the timestamp to start from.
    get https://packagist.org/metadata/changes.json >"$out/packagist-first.json"
    since=$(($(jq .timestamp "$out/packagist-first.json") - 3000000))
    get --fail "https://packagist.org/metadata/changes.json?since=$since" |
        jq -c '.actions |= .[:40]' >"$out/packagist-changes.json"

    xmlrpc changelog_last_serial '' >"$out/pypi-last-serial.xml"
    serial=$(sed -n 's/.*<int>\([0-9]*\)<\/int>.*/\1/p' "$out/pypi-last-serial.xml")
    xmlrpc changelog_since_serial "<param><value><int>$((serial - 3000))</int></value></param>" >"$tmp/pypi.xml"
    # The first rows and a few without a version or of a yank or removal; role rows name people.
    python3 -I - "$tmp/pypi.xml" >"$out/pypi-changelog.xml" <<'PY'
import re, sys
body = open(sys.argv[1]).read()
rows = list(re.finditer(r"<value><array><data>\n<value><string>.*?</data></array></value>\n", body, re.S))
named = [r.group() for r in rows if not re.search("Owner|Maintainer|invite|role", r.group())]
odd = [r for r in named[30:] if "<nil/>" in r][:4] + [r for r in named[30:] if re.search(">(yank|remove)", r)][:4]
keep = set(named[:30] + odd)
print(body[: rows[0].start()] + "".join(r for r in named if r in keep) + body[rows[-1].end() :], end="")
PY

    get --fail "https://index.golang.org/index?since=$(jq -nr 'now - 3600 | todate')&limit=50" >"$out/go-index.jsonl"

    gems=https://rubygems.org/versions
    get --fail -I "$gems" >"$tmp/h"
    headers "$tmp/h" >"$out/rubygems-versions-head.headers"
    length=$(sed -n 's/^[Cc]ontent-[Ll]ength: //p' "$out/rubygems-versions-head.headers")
    start=$((length - 3000))
    get --fail -r "$start-" "$gems" >"$tmp/tail"
    # From the first whole line to the middle of the last, asked for again so that the headers match.
    start=$((start + $(head -n 1 "$tmp/tail" | wc -c)))
    get --fail -D "$tmp/h" -r "$start-$((length - 12))" "$gems" >"$out/rubygems-versions-tail.txt"
    headers "$tmp/h" >"$out/rubygems-versions-tail.headers"

    # The first run's cursor is the database's update_seq, not an answer of _changes.
    get --fail https://replicate.npmjs.com/registry/ >"$out/npm-root.json"
    seq=$(($(jq .update_seq "$out/npm-root.json") - 1000))
    get --fail "https://replicate.npmjs.com/registry/_changes?since=$seq&limit=40" >"$out/npm-changes.json"

    get --fail -D "$tmp/h" https://index.crates.io/se/rd/serde >"$tmp/serde"
    headers "$tmp/h" >"$out/crates-sparse-serde.headers"
    tail -c 19000 "$tmp/serde" | sed 1d >"$out/crates-sparse-serde"

    get --fail -D "$tmp/h" https://repo1.maven.org/maven2/junit/junit/maven-metadata.xml >"$out/maven-metadata.xml"
    headers "$tmp/h" >"$out/maven-metadata.headers"

    # The pages seed-candidates.py --top reads, each cut to its first rows and the fields it reads.
    for registry in npm:npmjs.org pypi:pypi.org crates:crates.io packagist:packagist.org \
        maven:repo1.maven.org go:proxy.golang.org rubygems:rubygems.org; do
        sorts="dependent_packages_count downloads"
        case $registry in maven:* | go:*) sorts=dependent_packages_count ;; esac
        for sort in $sorts; do
            for page in 1 2 3; do
                sleep 1
                url="https://packages.ecosyste.ms/api/v1/registries/${registry#*:}/packages"
                get --fail --compressed "$url?sort=$sort&order=desc&per_page=100&page=$page" >"$tmp/page"
                jq '.[:10] | map({name, repository_url, homepage})' "$tmp/page" \
                    >"tests/fixtures/discover/ecosystems-${registry%:*}-$sort-$page.json"
            done
        done
    done
    rm -r "$tmp"
}
if [ "${1:-}" = --feeds ]; then
    feeds
    exit
fi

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

# popular.json: 18 popular names, each also known by registries other than its own.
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
