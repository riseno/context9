# The seed list

`libraries.json` holds the libraries an operator indexes ahead of anyone asking. `src/seed/list.rs`
is its schema and validator, and `cargo test --test seed_list` checks the committed file.

## Rules

300 libraries, ranked, in `seed/libraries.json`. Quotas by ecosystem, so one registry's size does not decide: npm 90, PyPI 60, crates.io 45, Packagist 30, Maven 30, Go 25, RubyGems 20 (a repository named by two registries counts once, for the one that ranks it higher; a freed slot goes to the next candidate of the same registry). Popularity = the registry's own download or dependents ranking (sources under Method). Excluded: `awesome-*` lists, applications and CLIs that are not libraries, tutorials, books, archived or private repositories, fewer than 1,000 stars, a licence `license::known` does not accept, a repository with no documentation (fewer than 10 doc files besides README and examples, unless it has a `docsUrl`). Every entry is reviewed by reading it; the exclusions and why are in `seed/EXCLUDED.md`.

## Method

The committed list was made on 2026-12-26 with `scripts/seed-candidates.py` (Python's standard
library, plus `curl` and `git`), from public read-only APIs:

```sh
python3 -I scripts/seed-candidates.py --out "$SCRATCH/candidates"
GITHUB_TOKEN=$(gh auth token) python3 -I scripts/seed-candidates.py --out "$SCRATCH/candidates" --resolve
python3 -I scripts/seed-candidates.py --out "$SCRATCH/candidates" --build
```

`$SCRATCH` is a directory outside the repository; answers are cached in `$SCRATCH/cache`.
`--resolve` follows each package to the GitHub repository its registry metadata names, reads stars,
licence (the one GitHub detects, as `library:seed` will), archived and fork from GitHub, counts doc
files in a tree-only shallow clone (not READMEs, licences or changelogs, nor files under examples,
tests, changelog folders or dot directories), and keeps a homepage as `docsUrl` when it answers (at
the address it redirects to, when that is another host). `overrides.json` corrects, by repository, a
wrong `docsUrl` (`null`: none), or names the repository that holds a library's docs, with its licence
and stars: `laravel/docs` for laravel/framework and `nestjs/docs.nestjs.com` for nestjs/nest. Such an
entry keeps the package's registry, name and rank. `vercel/ai` is absent because GitHub does not
recognise its licence. `--build` leaves out what `EXCLUDED.md`'s first table
names, fills the quotas and interleaves the registries, so that any prefix of the list holds them in
proportion: `library:seed` stopping at 260 takes 78 npm, 52 PyPI, 39 crates.io, 26 Packagist, 26
Maven, 22 Go and 17 RubyGems.

A registry's `rank` is a package's best place in the rankings below (1,000 names of each).

| Registry | Sources | Weakness |
| --- | --- | --- |
| npm | [ecosyste.ms](https://packages.ecosyste.ms/api/v1/registries/npmjs.org/packages) by dependent packages and by downloads | The registry's own search no longer orders by popularity. Both rankings are dominated by transitive plumbing, and miss widely asked frameworks (Prisma, Nuxt, Astro). |
| PyPI | [top-pypi-packages](https://hugovk.dev/top-pypi-packages/top-pypi-packages.min.json) (30-day downloads) and ecosyste.ms by dependent packages | Downloads count CI installs and dependencies. |
| crates.io | [crates.io](https://crates.io/api/v1/crates?sort=downloads) (all-time downloads) and ecosyste.ms by dependent packages | All-time downloads favour old, low-level crates. |
| Packagist | [popular.json](https://packagist.org/explore/popular.json) and ecosyste.ms by dependent packages | Symfony's read-only component splits fill the top. |
| RubyGems | ecosyste.ms by downloads and by dependent packages | RubyGems' search needs a query and bestgems.org's ranking answered 404, so both are a third party's copy. |
| Go | [ecosyste.ms](https://packages.ecosyste.ms/api/v1/registries/proxy.golang.org/packages) by dependent packages | Go publishes no popularity ranking: proxy.golang.org is a feed and pkg.go.dev has no API. Counts are of public modules only. |
| Maven | ecosyste.ms by dependent packages | Maven Central publishes no popularity ranking. Counts are of public artifacts only, and favour test and build dependencies. |

GitHub stars, which the plan named for Go and Maven, are recorded and held to the minimum but do not
rank: they put applications above the libraries most code depends on.

Other limits: doc files are counted by name, so a repository full of test fixtures passes; a
`docsUrl` is the project's declared homepage, which may be a landing page rather than its docs, and a
crawl of it stays under its path. A docs site is crawled only when the repository's own docs are thin,
and the indexer counts READMEs, licences and changelogs as docs, so some entries' sites are not read.
`title` is the name `library:seed` gives the library, for an entry whose repository's name is not the
library's (`laravel/docs` is "Laravel"); a `projectTitle` in the repository's `context9.json` wins.

## Regenerating

Delete `$SCRATCH` and run the three commands. Read the new shortlist (`candidates/shortlist.json`)
before building: add what is not a library people ask coding questions about to `EXCLUDED.md`'s first
table, check `overrides.json` and the list of well-known absences, then run
`cargo test --test seed_list`.

## The long list

`popular.json` is a list of 11,000 repositories for a self-hosted instance with room for them; the
committed 300 above stay the default. Seed it with `library:seed --file seed/popular.json`, with
`LIBRARY_CAP` above its length. Make it with:

```sh
GITHUB_TOKEN=... python3 -I scripts/seed-candidates.py --out "$SCRATCH/candidates" --top 11000
```

It reads ecosyste.ms's rankings for the seven registries (by dependent packages, and by downloads
where published), keeps one entry per GitHub repository, and orders them by each registry's place
divided by its weight (`WEIGHTS`). It leaves out forks, archived and private repositories, licences
context9 does not index, fewer than `--min-stars` (100) stars, awesome lists, courses and tutorials
by name or topic, the script's `NOT_A_REPO`, `EXCLUDED.md`'s hand table, and repositories with neither a docs folder nor a
README of 1,500 bytes. The entries are not reviewed one by one, so some are applications. It reads no
docs sites: entries have no `docsUrl`.

## Excluded names

A repository whose name matches one of these is refused (`*` stands for the rest of the name):
`awesome-*`, `*-tutorial`, `*-examples`, `learn-*`, `*-book`.

## Format

```json
{
  "generated": "2026-12-26",
  "entries": [
    {
      "repo": "owner/name",
      "registries": [{ "registry": "npm", "name": "name", "rank": 1 }],
      "docsUrl": "https://docs.example.com",
      "license": "MIT",
      "stars": 5000,
      "note": "optional"
    }
  ]
}
```

Entries are in priority order. `repo` is a lowercase GitHub `owner/name`. `registry` is `npm`,
`pypi`, `crates`, `packagist`, `rubygems`, `go` or `maven`; `rank` starts at 1. `license` is an SPDX
identifier. `docsUrl` and `note` may be left out.
