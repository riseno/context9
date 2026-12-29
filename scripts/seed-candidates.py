#!/usr/bin/env python3
"""Makes seed/libraries.json. Run from the repository root as `python3 -I scripts/seed-candidates.py`.

  --out DIR              fetch each registry's ranking into DIR/<registry>.json
  --out DIR --resolve    map candidates to GitHub repositories and filter them into DIR/shortlist.json
  --out DIR --build      apply seed/EXCLUDED.md's hand table, fill the quotas, write the list
  --out DIR --top N      a long list for a self-hosted instance, into DIR/popular.json (GITHUB_TOKEN)
  --self-check

Public read-only APIs only. Answers are cached in DIR/../cache, so a rerun costs nothing; delete the
cache to regenerate. --resolve needs GITHUB_TOKEN in the environment. Everything read is untrusted.
"""

import argparse
import concurrent.futures
import datetime
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

AGENT = "context9-seed/1"
MAX_BYTES = 64 * 1024 * 1024
QUOTAS = {"npm": 90, "pypi": 60, "crates": 45, "packagist": 30, "maven": 30, "go": 25, "rubygems": 20}
ECOSYSTEMS = {
    "npm": "npmjs.org",
    "pypi": "pypi.org",
    "crates": "crates.io",
    "packagist": "packagist.org",
    "maven": "repo1.maven.org",
    "go": "proxy.golang.org",
    "rubygems": "rubygems.org",
}
# Mirrors src/ingest/license.rs and src/seed/list.rs; `cargo test --test seed_list` holds the result to them.
LICENSES = {
    name.lower(): name
    for name in (
        "MIT Apache-2.0 BSD-3-Clause BSD-2-Clause ISC MPL-2.0 GPL-3.0-only GPL-2.0-only "
        "LGPL-3.0-only LGPL-2.1-only AGPL-3.0-only BSL-1.0"
    ).split()
}
LICENSES.update({name[: -len("-only")]: full for name, full in list(LICENSES.items()) if name.endswith("-only")})
EXCLUDED_NAMES = re.compile(r"^(awesome-.*|.*-tutorial|.*-examples|learn-.*|.*-book)$")
MIN_STARS = 1000
MIN_DOC_FILES = 10
# Candidates kept per registry that pass every filter, for the curator to choose the quota from.
SPARE = 3.5
NOT_A_DOCS_SITE = (
    "github.com gitlab.com bitbucket.org npmjs.com npmjs.org npm.im pypi.org pypi.python.org crates.io "
    "packagist.org rubygems.org mvnrepository.com central.sonatype.com search.maven.org discord.gg discord.com twitter.com x.com "
    "youtube.com opencollective.com patreon.com medium.com "
    # Company and product front pages that projects name as their homepage.
    "thoughtbot.com stripe.com ollama.com"
).split()
GENERATED = "## Removed by the filters"


def fetch(cache, url, delay=0.0, data=None, headers=None, key=None):
    """The body of `url`, cached; None for a 404 or 410. Waits out rate limits; two tries otherwise."""
    path = cache / hashlib.sha256((key or url).encode()).hexdigest()
    if path.exists():
        body = path.read_bytes()
        return body or None
    failures = waits = 0
    while True:
        time.sleep(delay)
        request = urllib.request.Request(url, data=data, headers={"User-Agent": AGENT, **(headers or {})})
        try:
            with urllib.request.urlopen(request, timeout=90) as response:
                body = response.read(MAX_BYTES + 1)
            if len(body) > MAX_BYTES:
                raise SystemExit(f"{url}: more than {MAX_BYTES} bytes")
            break
        except urllib.error.HTTPError as error:
            if error.code in (404, 410):
                body = b""
                break
            # A refusal is a rate limit, waited out for about an hour at most.
            if error.code in (403, 429) and waits < 60:
                waits += 1
                wait = int(error.headers.get("retry-after") or 60)
                print(f"rate limited by {urllib.parse.urlsplit(url).netloc}, waiting {wait}s", flush=True)
                time.sleep(min(wait, 900))
                continue
            failures += 1
            if failures == 2:
                raise
        except OSError:
            failures += 1
            if failures == 2:
                raise
        time.sleep(5)
    path.write_bytes(body)
    return body or None


def github_repo(url):
    """`owner/name` of a GitHub repository link as package metadata writes one, else None."""
    if not isinstance(url, str):
        return None
    found = re.search(r"(?:^|//|@)(?:www\.)?github(?:\.com[/:]|:)([A-Za-z0-9][\w.-]*)/([A-Za-z0-9_][\w.-]*)", url)
    if not found or found[1].lower() in ("sponsors", "orgs", "users"):
        return None
    return f"{found[1]}/{found[2].removesuffix('.git')}".lower()


def docs_url(raw):
    """`raw` as a docs site the seeder may crawl (repo_config::docs_url), else None."""
    if not isinstance(raw, str) or len(raw) > 400 or any(c.isspace() for c in raw):
        return None
    raw = re.sub(r"^http://", "https://", raw.split("#")[0])
    try:
        url = urllib.parse.urlsplit(raw)
        host, port = url.hostname or "", url.port
    except ValueError:
        return None
    if url.scheme != "https" or port or "@" in url.netloc or url.query or not re.fullmatch(r"[a-z0-9.-]+\.[a-z]+", host):
        return None
    if any(host == other or host.endswith("." + other) for other in NOT_A_DOCS_SITE):
        return None
    path = url.path or "/"
    # As repo_config::docs_url reads it: a last segment without an extension names a directory.
    if not path.endswith("/") and not re.search(r"\.[A-Za-z][^.]*$", path.rsplit("/", 1)[1]):
        path += "/"
    return urllib.parse.urlunsplit(("https", url.netloc.lower(), path, "", ""))


def merge(*rankings):
    """One ranking of several: each name at its best place in any, in that order."""
    best = {}
    for ranking in rankings:
        for place, candidate in enumerate(ranking):
            name = candidate["name"].lower()
            old = best.get(name)
            if old is None:
                best[name] = (place, candidate)
            else:
                # The first ranking's metadata wins; a later one only fills its blanks.
                filled = {**candidate, **{k: v for k, v in old[1].items() if v}}
                best[name] = (min(place, old[0]), filled)
    return [candidate for _, candidate in sorted(best.values(), key=lambda item: item[0])]


def ecosystems(cache, registry, count, sort):
    found = []
    for page in range(1, (count + 99) // 100 + 1):
        url = (
            f"https://packages.ecosyste.ms/api/v1/registries/{ECOSYSTEMS[registry]}/packages"
            f"?sort={sort}&order=desc&per_page=100&page={page}"
        )
        found += [
            {"name": p["name"], "repo_url": p.get("repository_url"), "homepage": p.get("homepage")}
            for p in json.loads(fetch(cache, url, delay=1))
        ]
    return found[:count]


def downloads(cache, registry, count):
    """A download ranking: the registry's own, or ecosyste.ms's copy of it for npm and RubyGems."""
    if registry == "pypi":
        url = "https://hugovk.dev/top-pypi-packages/top-pypi-packages.min.json"
        return [{"name": row["project"]} for row in json.loads(fetch(cache, url))["rows"][:count]]
    if registry == "crates":
        found = []
        for page in range(1, (count + 99) // 100 + 1):
            url = f"https://crates.io/api/v1/crates?sort=downloads&per_page=100&page={page}"
            found += [
                {"name": c["name"], "repo_url": c.get("repository"), "homepage": c.get("homepage")}
                for c in json.loads(fetch(cache, url, delay=1))["crates"]
            ]
        return found[:count]
    if registry == "packagist":
        found = []
        for page in range(1, (count + 99) // 100 + 1):
            url = f"https://packagist.org/explore/popular.json?per_page=100&page={page}"
            found += [{"name": p["name"]} for p in json.loads(fetch(cache, url, delay=1))["packages"]]
        return found[:count]
    if registry in ("npm", "rubygems"):
        return ecosystems(cache, registry, count, "downloads")
    return []


def candidates(cache, registry, count):
    ranked = merge(downloads(cache, registry, count), ecosystems(cache, registry, count, "dependent_packages_count"))
    return [{"rank": place, **candidate} for place, candidate in enumerate(ranked, 1)]


def registry_links(cache, registry, name):
    """(repository links, homepages) from the registry's own metadata, for a name the ranking gave none."""
    quoted = urllib.parse.quote(name)
    if registry == "pypi":
        body = fetch(cache, f"https://pypi.org/pypi/{quoted}/json")
        info = json.loads(body)["info"] if body else {}
        urls = {k.lower(): v for k, v in (info.get("project_urls") or {}).items()}
        labels = ("source", "source code", "repository", "code", "github", "download", "homepage")
        home = info.get("home_page")
        return (
            [urls.get(label) for label in labels] + [home],
            [urls.get("documentation"), urls.get("homepage"), home],
        )
    if registry == "packagist":
        body = fetch(cache, f"https://repo.packagist.org/p2/{urllib.parse.quote(name.lower())}.json")
        versions = json.loads(body)["packages"].get(name.lower()) if body else None
        latest = versions[0] if versions else {}
        return [(latest.get("source") or {}).get("url")], [latest.get("homepage")]
    return [], []


def locate(cache, registry, candidate):
    """The candidate's `owner/name` and homepages."""
    repos, homes = [candidate.get("repo_url")], [candidate.get("homepage")]
    if registry == "go":
        repos.append("https://" + candidate["name"])
    repo = next(filter(None, map(github_repo, repos)), None)
    if repo is None or registry in ("pypi", "packagist"):
        more_repos, more_homes = registry_links(cache, registry, candidate["name"])
        repo = next(filter(None, map(github_repo, more_repos)), repo)
        homes = more_homes + homes
    return repo or next(filter(None, map(github_repo, homes)), None), [h for h in homes if h]


def metadata(cache, repos):
    """GitHub's metadata of each repository (None: not found), 40 to a query."""
    token = os.environ["GITHUB_TOKEN"]
    fields = (
        "nameWithOwner stargazerCount isArchived isFork isPrivate homepageUrl description "
        "licenseInfo { spdxId }"
    )
    found = {}
    for start in range(0, len(repos), 40):
        batch = repos[start : start + 40]
        aliases = []
        for i, repo in enumerate(batch):
            owner, name = repo.split("/", 1)
            aliases.append(f"r{i}: repository(owner: {json.dumps(owner)}, name: {json.dumps(name)}) {{ {fields} }}")
        query = json.dumps({"query": "{" + " ".join(aliases) + "}"})
        body = fetch(
            cache,
            "https://api.github.com/graphql",
            delay=1,
            data=query.encode(),
            headers={"Authorization": f"Bearer {token}"},
            key=query,
        )
        answer = json.loads(body)
        if not answer.get("data"):
            raise SystemExit(f"GitHub answered no data: {answer.get('errors')}")
        found.update({repo: answer["data"].get(f"r{i}") for i, repo in enumerate(batch)})
    return found


def count_docs(paths):
    """The documents among `paths`: not a README, licence or changelog, nor a file under examples,
    tests, changelog folders or a dot directory (agent notes, changesets)."""
    skipped = (
        "node_modules vendor target dist __pycache__ examples example test tests testdata fixtures "
        "changelog changelog.d relnotes"
    ).split()
    spdx = "mit|apache|bsd|isc|mpl|gpl|lgpl|agpl|bsl|boost|unlicense|cc0"
    not_a_doc = (
        r"(readme|changelog)([-_.].*)?|(changes|history)(\.\w+)?|"
        rf"(({spdx})[-_])?(license|licence|copying)([-_.]({spdx}|lesser|[0-9]+|md|markdown|txt|rst))*"
    )
    rst_txt = any(p.startswith(("docs/", "doc/")) and p.endswith((".rst", "/conf.py")) for p in paths)
    endings = (".md", ".mdx", ".markdown", ".rst", ".ipynb") + ((".txt",) if rst_txt else ())
    count = 0
    for path in paths:
        *folders, name = path.lower().split("/")
        count += (
            name.endswith(endings)
            and not re.fullmatch(not_a_doc, name)
            and not any(f in skipped or f.startswith(".") for f in folders)
        )
    return count


def doc_files(cache, repo):
    """count_docs of the default branch, from a tree-only shallow clone; None if it cannot be read."""
    path = cache / ("paths-" + repo.replace("/", "__"))
    if not path.exists():
        env = {**os.environ, "GIT_TERMINAL_PROMPT": "0", "GIT_ALLOW_PROTOCOL": "https"}
        env.pop("GITHUB_TOKEN", None)
        directory = tempfile.mkdtemp(prefix="clone-", dir=cache.parent)
        try:
            url = f"https://github.com/{repo}.git"
            clone = ["git", "clone", "-q", "--depth", "1", "--filter=blob:none", "--no-checkout", url, directory]
            subprocess.run(clone, env=env, check=True, timeout=600)
            tree = subprocess.run(
                ["git", "-C", directory, "ls-tree", "-r", "-z", "--name-only", "HEAD"],
                env=env, check=True, capture_output=True, timeout=120,
            ).stdout
        except subprocess.SubprocessError as error:
            print(f"{repo}: {type(error).__name__}", flush=True)
            return None
        finally:
            shutil.rmtree(directory, ignore_errors=True)
        path.write_bytes(tree)
    return count_docs(path.read_bytes().decode("utf-8", "replace").split("\0"))


def answers(cache, url):
    """`url` if it answers, else None. Where it redirects to another host, which the crawler would not
    follow, the address there; a redirect within the host is often this machine's locale or a version."""
    path = cache / ("site-" + hashlib.sha256(url.encode()).hexdigest())
    if not path.exists():
        curl = ["curl", "-qsSL", "--fail", "--proto", "=https", "--max-time", "30", "--max-filesize", str(MAX_BYTES)]
        curl += ["-A", AGENT, "-H", "Accept: text/html", "-o", os.devnull, "-w", "%{url_effective}", "--", url]
        got = subprocess.run(curl, capture_output=True, text=True)
        path.write_text(got.stdout if got.returncode == 0 else "")
    final = docs_url(path.read_text())
    if final and urllib.parse.urlsplit(final).netloc == urllib.parse.urlsplit(url).netloc:
        return url
    return final


def rejected(meta):
    """Why GitHub's metadata rules a repository out, else None."""
    if meta is None:
        return "repository not found"
    licence = (meta["licenseInfo"] or {}).get("spdxId")
    name = meta["nameWithOwner"].split("/")[1].lower()
    if meta["isPrivate"] or meta["isArchived"]:
        return "archived or private"
    if meta["isFork"]:
        return "a fork"
    if meta["stargazerCount"] < MIN_STARS:
        return "fewer than 1,000 stars"
    if (licence or "").lower() not in LICENSES:
        return f"licence {licence or 'none'} is not one context9 indexes"
    if EXCLUDED_NAMES.match(name):
        return "excluded name"
    return None


def resolve_registry(cache, registry, ranked, overrides):
    """The best candidates that pass the filters, SPARE times the quota, and those that did not."""
    wanted = int(QUOTAS[registry] * SPARE)
    kept, dropped, seen = [], [], set()
    for start in range(0, len(ranked), 80):
        batch = ranked[start : start + 80]
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            located = list(pool.map(lambda c: locate(cache, registry, c), batch))
        meta = metadata(cache, sorted({repo for repo, _ in located if repo}))
        passing = []
        for candidate, (repo, homes) in zip(batch, located):
            row = {"rank": candidate["rank"], "package": candidate["name"], "registry": registry}
            reason = rejected(meta[repo]) if repo else "no GitHub repository in its metadata"
            if reason:
                dropped.append({**row, "repo": repo, "reason": reason})
                continue
            info = meta[repo]
            repo = info["nameWithOwner"].lower()
            if repo in seen:
                continue
            seen.add(repo)
            licence = LICENSES[info["licenseInfo"]["spdxId"].lower()]
            declared = [info["homepageUrl"], *homes]
            if "docsUrl" in overrides.get(repo, {}):
                declared = [overrides[repo]["docsUrl"]]
            sites = list(dict.fromkeys(filter(None, map(docs_url, declared))))
            passing.append(
                {
                    **row,
                    "repo": repo,
                    "stars": info["stargazerCount"],
                    "license": licence,
                    "docsUrl": sites,
                    "description": (info["description"] or "")[:110],
                }
            )
        with concurrent.futures.ThreadPoolExecutor(6) as pool:
            sites = list(pool.map(lambda r: next(filter(None, (answers(cache, u) for u in r["docsUrl"])), None), passing))
            counts = list(pool.map(lambda r: doc_files(cache, r["repo"]), passing))
        for row, site, docs in zip(passing, sites, counts):
            row["docsUrl"], row["docs"] = site, docs
            if docs is None:
                dropped.append({**row, "reason": "the repository could not be cloned"})
            elif docs < MIN_DOC_FILES and not site:
                dropped.append({**row, "reason": f"{docs} doc files and no docs site"})
            else:
                kept.append(row)
        print(f"{registry}: {len(kept)}/{wanted} after {start + len(batch)} candidates", flush=True)
        if len(kept) >= wanted:
            break
    return kept[:wanted], [d for d in dropped if d["rank"] <= kept[:wanted][-1]["rank"]]


def hand_exclusions(markdown):
    """(registry, package) of each row of EXCLUDED.md's hand-written table."""
    hand = markdown.split(GENERATED)[0]
    return {(m[2], m[1].lower()) for m in re.finditer(r"^\| `([^`]+)` \| (\w+) \|", hand, re.M)}


def choose(shortlists, excluded):
    """The list: each registry's quota from its shortlist, one entry per repository, interleaved so
    that every prefix holds each registry in proportion to its quota."""
    repos = {}
    for registry, rows in shortlists.items():
        for row in rows:
            if (registry, row["package"].lower()) not in excluded:
                repos.setdefault(row["repo"], []).append(row)
    owners = {}
    for rows in repos.values():
        rows.sort(key=lambda r: (r["rank"], list(QUOTAS).index(r["registry"])))
        owners.setdefault(rows[0]["registry"], []).append(rows)
    ordered = []
    for order, (registry, quota) in enumerate(QUOTAS.items()):
        chosen = sorted(owners.get(registry, []), key=lambda rows: rows[0]["rank"])[:quota]
        if len(chosen) < quota:
            raise SystemExit(f"{registry}: {len(chosen)} of {quota}; raise --per-registry or SPARE")
        ordered += [((place + 0.5) / quota, order, rows) for place, rows in enumerate(chosen)]
    return [rows for _, _, rows in sorted(ordered, key=lambda item: item[:2])]


def load_overrides(seed):
    """Hand corrections by repository: `docsUrl` (null: none), or another `repo` that holds the docs,
    with its `license`, `stars`, a `title` for `library:seed` to give it and a `note`."""
    return json.loads((seed / "overrides.json").read_text())


def entry(rows, overrides):
    best = rows[0]
    registries = [{"registry": r["registry"], "name": r["package"], "rank": r["rank"]} for r in rows]
    found = {"repo": best["repo"], "registries": registries}
    site = next((r["docsUrl"] for r in rows if r["docsUrl"]), None)
    found.update({"docsUrl": site, "license": best["license"], "stars": best["stars"]})
    override = overrides.get(best["repo"], {})
    if "repo" in override:
        found["docsUrl"] = None
    found.update(override)
    found["docsUrl"] = found["docsUrl"] and docs_url(found["docsUrl"])
    return {key: value for key, value in found.items() if value is not None}


def build(out, seed):
    shortlist = json.loads((out / "shortlist.json").read_text())
    excluded = seed / "EXCLUDED.md"
    markdown = excluded.read_text()
    overrides = load_overrides(seed)
    entries = [entry(rows, overrides) for rows in choose(shortlist["kept"], hand_exclusions(markdown))]
    write_list(seed / "libraries.json", entries)
    excluded.write_text(markdown.split(GENERATED)[0] + filtered_table(shortlist["dropped"]))
    print(f"{len(entries)} entries")


def filtered_table(dropped):
    """The filters' removals worth reading: one row per repository that clears the stars bar (and the
    top of each ranking that names no repository); the rest are counted."""
    cell = lambda text: str(text).replace("|", "/").replace("`", "")
    rows, seen, counted = [], set(), {}
    for d in sorted(dropped, key=lambda d: (list(QUOTAS).index(d["registry"]), d["rank"])):
        reason = d["reason"]
        unnamed = reason == "no GitHub repository in its metadata"
        if reason in ("fewer than 1,000 stars", "repository not found") or (unnamed and d["rank"] > 100):
            counted[reason] = counted.get(reason, 0) + 1
            continue
        key = (d["registry"], d.get("repo") or d["package"])
        if key in seen:
            continue
        seen.add(key)
        rows.append(f"| `{cell(d['package'])}` | {d['registry']} | {d['rank']} | {cell(reason)} |\n")
    head = f"{GENERATED}\n\nWritten by `scripts/seed-candidates.py --build`, for candidates ranked above the last one kept.\n"
    head += "Not listed one by one: " + "; ".join(f"{n} packages with {why}" for why, n in sorted(counted.items()))
    return head + ".\n\n| Package | Registry | Rank | Reason |\n| --- | --- | --- | --- |\n" + "".join(rows)


# The long list (--top): no quotas and no docs-site probing. A registry's weight is its share of the
# head of the list; one that runs out leaves its places to the others.
WEIGHTS = {"npm": 30, "pypi": 20, "crates": 15, "packagist": 10, "maven": 10, "go": 10, "rubygems": 5}
# Names read from each ranking, in thousands.
PAGES = {"npm": 15, "pypi": 8, "crates": 8, "packagist": 7, "maven": 8, "go": 8, "rubygems": 5}
DOC_FOLDERS = {"doc", "docs", "documentation", "guide", "guides", "website", "site"}
MIN_README_BYTES = 1500
NOT_A_LIBRARY = re.compile(r"(^|-)(awesome|tutorials?|course|interview|roadmap|cheatsheet|boilerplate)($|-)")
# Type stubs for other projects' packages, and end-user applications the registries also carry.
NOT_A_REPO = set(
    "definitelytyped/definitelytyped alacritty/alacritty niri-wm/niri spyder-ide/spyder sxyazi/yazi thonny/thonny "
    "wahdalo/tiktok-facebook-reuploader".split()
)


def rankings(cache, registry):
    """[(repo, package, rank)] of a registry, best first, one row per repository."""
    sorts = ["dependent_packages_count"]
    if registry not in ("maven", "go"):  # Neither publishes download counts.
        sorts.append("downloads")
    found = []
    for sort in sorts:
        ranking = []
        for page in range(1, PAGES[registry] * 10 + 1):
            url = (
                f"https://packages.ecosyste.ms/api/v1/registries/{ECOSYSTEMS[registry]}/packages"
                f"?sort={sort}&order=desc&per_page=100&page={page}"
            )
            # A row is some 140 KB of JSON; compressed, a page is a tenth of that.
            body = fetch(cache, url, delay=1, headers={"Accept-Encoding": "gzip"}) or b"[]"
            rows = json.loads(gzip.decompress(body) if body[:2] == b"\x1f\x8b" else body)
            ranking += [
                {"name": p["name"], "repo_url": p.get("repository_url"), "homepage": p.get("homepage")} for p in rows
            ]
            print(f"{registry} by {sort}: {len(ranking)}", flush=True)
            if len(rows) < 100:
                break
        found.append(ranking)
    rows, seen = [], set()
    for rank, candidate in enumerate(merge(*found), 1):
        links = [candidate.get("repo_url"), candidate.get("homepage")]
        if registry == "go":
            links.insert(1, "https://" + candidate["name"])
        repo = next(filter(None, map(github_repo, links)), None)
        if repo and repo not in seen:
            seen.add(repo)
            rows.append((repo, candidate["name"], rank))
    return rows


def interleave(per_registry):
    """The repositories in list order, each with every registry's (package, rank) for it."""
    places, ranked = {}, {}
    for order, (registry, rows) in enumerate(per_registry.items()):
        for place, (repo, package, rank) in enumerate(rows, 1):
            key = (place / WEIGHTS[registry], order)
            places[repo] = min(key, places.get(repo, key))
            ranked.setdefault(repo, []).append({"registry": registry, "name": package, "rank": rank})
    return [(repo, ranked[repo]) for repo in sorted(places, key=places.get)]


def ask(cache, parts):
    """GitHub's data for `repository` selections, as [(owner/name, fields)]: only a whole answer is
    cached, a refused one waited out, and one too slow to make (502) asked for in halves."""
    aliases = []
    for i, (repo, fields) in enumerate(parts):
        owner, name = repo.split("/", 1)
        aliases.append(f"r{i}: repository(owner: {json.dumps(owner)}, name: {json.dumps(name)}) {{ {fields} }}")
    query = "{" + " ".join(aliases) + "}"
    path = cache / ("graphql-" + hashlib.sha256(query.encode()).hexdigest())
    for attempt in range(60):
        if path.exists():
            answer = json.loads(path.read_bytes())
            break
        time.sleep(1)
        request = urllib.request.Request(
            "https://api.github.com/graphql",
            data=json.dumps({"query": query}).encode(),
            headers={"User-Agent": AGENT, "Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}"},
        )
        left, reset = 1000, 0
        try:
            with urllib.request.urlopen(request, timeout=90) as response:
                body = response.read(MAX_BYTES)
                left = int(response.headers.get("x-ratelimit-remaining") or left)
                reset = int(response.headers.get("x-ratelimit-reset") or reset)
            answer = json.loads(body)
        except (OSError, ValueError) as error:
            answer = {"errors": [{"message": str(error)}]}
        # A repository that is gone is an error beside the data; any other error spoils the answer.
        if answer.get("data") and all(e.get("type") == "NOT_FOUND" for e in answer.get("errors", [])):
            path.write_bytes(body)
            # Leave some of the hour's points for whatever else holds the token.
            if left < 500:
                time.sleep(max(0, reset - time.time()) + 5)
            break
        print(f"GitHub: {str(answer.get('errors') or answer)[:200]}", flush=True)
        if len(parts) > 1 and attempt == 1:
            half = len(parts) // 2
            return ask(cache, parts[:half]) + ask(cache, parts[half:])
        time.sleep(30 * min(attempt + 1, 10))
    else:
        raise SystemExit("GitHub would not answer")
    return [answer["data"].get(f"r{i}") for i in range(len(parts))]


def graphql(cache, repos):
    """metadata() for the long list, with the root folder's names, and the README's size where no
    docs folder settles it (sizes for a whole tree are too slow for GitHub to answer)."""
    fields = (
        "nameWithOwner stargazerCount isArchived isFork isPrivate isDisabled description licenseInfo { spdxId } "
        "repositoryTopics(first: 20) { nodes { topic { name } } } "
        'root: object(expression: "HEAD:") { ... on Tree { entries { name type } } }'
    )
    found = dict(zip(repos, ask(cache, [(repo, fields) for repo in repos])))
    readmes = []
    for repo, meta in found.items():
        entries = ((meta or {}).get("root") or {}).get("entries", [])
        if not any(e["type"] == "tree" and e["name"].lower() in DOC_FOLDERS for e in entries):
            readmes += [(repo, e) for e in entries if e["type"] == "blob" and e["name"].lower().startswith("readme")]
    if readmes:
        size = "object(expression: {}) {{ ... on Blob {{ byteSize }} }}"
        answers = ask(cache, [(repo, size.format(json.dumps("HEAD:" + e["name"]))) for repo, e in readmes])
        for (_, entry), answer in zip(readmes, answers):
            entry["object"] = (answer or {}).get("object")
    return found


def unlisted(meta, min_stars):
    """Why the long list leaves a repository out, else None."""
    if meta is None:
        return "repository not found"
    name = meta["nameWithOwner"].lower()
    topics = [node["topic"]["name"] for node in (meta.get("repositoryTopics") or {}).get("nodes", [])]
    if meta["isPrivate"] or meta["isArchived"] or meta.get("isDisabled"):
        return "archived or private"
    if meta["isFork"]:
        return "a fork"
    if meta["stargazerCount"] < min_stars:
        return "too few stars"
    if ((meta["licenseInfo"] or {}).get("spdxId") or "").lower() not in LICENSES:
        return "licence not indexed"
    if (
        name in NOT_A_REPO
        or EXCLUDED_NAMES.match(name.split("/")[1])
        or any(NOT_A_LIBRARY.search(word) for word in [name.split("/")[1], *topics])
        or re.search(r"\b(awesome|curated) list\b", (meta["description"] or "").lower())
    ):
        return "not a library"
    entries = (meta.get("root") or {}).get("entries", [])
    for entry in entries:
        low = entry["name"].lower()
        if entry["type"] == "tree" and low in DOC_FOLDERS:
            return None
        # A README that is a link or a stub says nothing.
        if low.startswith("readme") and ((entry.get("object") or {}).get("byteSize") or 0) >= MIN_README_BYTES:
            return None
    return "no docs"


def top(cache, out, seed, count, min_stars):
    per_registry = {registry: rankings(cache, registry) for registry in WEIGHTS}
    excluded = hand_exclusions((seed / "EXCLUDED.md").read_text())
    per_registry = {
        registry: [row for row in rows if (registry, row[1].lower()) not in excluded]
        for registry, rows in per_registry.items()
    }
    ordered = interleave(per_registry)
    print(f"{len(ordered)} repositories named", flush=True)
    entries, seen, dropped = [], set(), {}
    pool = concurrent.futures.ThreadPoolExecutor(3)
    for start in range(0, len(ordered), 240):
        batch = ordered[start : start + 240]
        chunks = [[repo for repo, _ in batch[i : i + 40]] for i in range(0, len(batch), 40)]
        found = {}
        for answered in pool.map(lambda chunk: graphql(cache, chunk), chunks):
            found.update(answered)
        for repo, registries in batch:
            meta = found[repo]
            reason = unlisted(meta, min_stars)
            name = meta["nameWithOwner"].lower() if meta else repo
            if reason:
                dropped[reason] = dropped.get(reason, 0) + 1
            elif name not in seen:
                seen.add(name)
                entries.append(
                    {
                        "repo": name,
                        "registries": registries,
                        "license": LICENSES[meta["licenseInfo"]["spdxId"].lower()],
                        "stars": meta["stargazerCount"],
                    }
                )
        if start % 1920 == 0:
            print(f"{len(entries)}/{count} after {start + len(batch)} repositories; left out: {dropped}", flush=True)
        # Written as it grows: its head is final, so seeding can begin on it.
        write_list(out / "popular.json", entries[:count])
        if len(entries) >= count:
            break
    print(f"{len(entries[:count])} entries; left out: {dropped}")


def write_list(path, entries):
    lines = ",\n".join("    " + json.dumps(e) for e in entries)
    part = path.with_suffix(".part")
    part.write_text(f'{{\n  "generated": "{datetime.date.today()}",\n  "entries": [\n{lines}\n  ]\n}}\n')
    part.replace(path)


def self_check():
    assert github_repo("git+https://github.com/Acme/Widget.git#main") == "acme/widget"
    assert github_repo("git@github.com:acme/widget") == "acme/widget"
    assert github_repo("https://github.com/sponsors/acme") is None
    assert github_repo("https://notgithub.com/acme/widget") is None
    assert docs_url("http://Widget.dev") == "https://widget.dev/"
    assert docs_url("https://github.com/acme/widget#readme") is None
    assert docs_url("https://10.0.0.1/") is None
    junk = "README.md a/README.md LICENSE.md a/CHANGELOG-2.x.md .changeset/x.md tests/y.md examples/b.md c.rs"
    junk += " LICENSE-APACHE-2.0.md docs/MIT-LICENSE.txt"
    assert count_docs([*junk.split(), "docs/a.md", "docs/history-api.md", "requirements.txt"]) == 2
    assert count_docs(["docs/license-keys.md"]) == 1
    assert docs_url("https://pkg.go.dev/github.com/a/b") == "https://pkg.go.dev/github.com/a/b/"
    assert docs_url("https://a.dev/index.html") == "https://a.dev/index.html"
    moved = entry([{**dict(registry="npm", package="p", rank=1, repo="a/b", license="MIT", stars=1000),
                    "docsUrl": "https://old.dev/"}], {"a/b": {"repo": "a/docs", "title": "B"}})
    assert moved["repo"] == "a/docs" and moved["title"] == "B" and "docsUrl" not in moved
    assert [c["name"] for c in merge([{"name": "a"}, {"name": "b"}], [{"name": "c"}, {"name": "a"}])] == ["a", "c", "b"]
    row = lambda registry, n: {"registry": registry, "package": f"p{n}", "rank": n, "repo": f"{registry}/{n}"}
    lists = {r: [row(r, n) for n in range(1, q + 4)] for r, q in QUOTAS.items()}
    lists["pypi"][4]["repo"] = "npm/9"  # npm ranks it lower: it is PyPI's.
    chosen = choose(lists, {("npm", "p1")})
    assert len(chosen) == 300 and len({rows[0]["repo"] for rows in chosen}) == 300
    assert next(rows[0] for rows in chosen if rows[0]["repo"] == "npm/9")["registry"] == "pypi"
    for registry, quota in QUOTAS.items():
        assert abs(sum(rows[0]["registry"] == registry for rows in chosen[:260]) - quota * 260 / 300) <= 1
    assert hand_exclusions("| `A` | npm | x |\n" + GENERATED + "\n| `b` | npm | 1 | y |") == {("npm", "a")}
    order = interleave({"npm": [("a/x", "x", 1), ("a/y", "y", 2)], "rubygems": [("a/z", "z", 1), ("a/x", "gx", 2)]})
    assert [repo for repo, _ in order] == ["a/x", "a/y", "a/z"] and len(order[0][1]) == 2
    meta = dict(nameWithOwner="A/Widget", stargazerCount=200, isArchived=False, isFork=False, isPrivate=False,
                licenseInfo={"spdxId": "MIT"}, description="A widget",
                root={"entries": [{"name": "README.md", "type": "blob", "object": {"byteSize": 4000}}]})
    assert unlisted(meta, 100) is None
    assert unlisted({**meta, "root": {"entries": [{"name": "docs", "type": "tree"}]}}, 100) is None
    assert unlisted({**meta, "root": {"entries": []}}, 100) == "no docs"
    assert unlisted({**meta, "nameWithOwner": "a/awesome-widgets"}, 100) == "not a library"
    assert unlisted({**meta, "isArchived": True}, 100) == "archived or private"
    assert unlisted(meta, 500) == "too few stars"
    print("ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--per-registry", type=int, default=1000)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--resolve", action="store_true")
    mode.add_argument("--build", action="store_true")
    mode.add_argument("--self-check", action="store_true")
    mode.add_argument("--top", type=int)
    parser.add_argument("--min-stars", type=int, default=100)
    args = parser.parse_args()
    if args.self_check:
        return self_check()
    if args.out is None:
        parser.error("--out is required")
    out = args.out.resolve()
    cache = out.parent / "cache"
    cache.mkdir(parents=True, exist_ok=True)
    out.mkdir(exist_ok=True)
    if args.build:
        return build(out, Path("seed"))
    if args.top:
        return top(cache, out, Path("seed"), args.top, args.min_stars)
    if args.resolve:
        kept, dropped = {}, []
        for registry in QUOTAS:
            ranked = json.loads((out / f"{registry}.json").read_text())
            kept[registry], lost = resolve_registry(cache, registry, ranked, load_overrides(Path("seed")))
            dropped += lost
        (out / "shortlist.json").write_text(json.dumps({"kept": kept, "dropped": dropped}, indent=1))
        return
    for registry in QUOTAS:
        found = candidates(cache, registry, args.per_registry)
        (out / f"{registry}.json").write_text(json.dumps(found, indent=1))
        print(f"{registry}: {len(found)} candidates", flush=True)


if __name__ == "__main__":
    main()
