# The seed list

`libraries.json` holds the libraries an operator indexes ahead of anyone asking. `src/seed/list.rs`
is its schema and validator, and `cargo test --test seed_list` checks the committed file.

## Rules

300 libraries, ranked, in `seed/libraries.json`. Quotas by ecosystem, so one registry's size does not decide: npm 90, PyPI 60, crates.io 45, Packagist 30, Maven 30, Go 25, RubyGems 20 (a repository named by two registries counts once, for the one that ranks it higher; a freed slot goes to the next candidate of the same registry). Popularity = the registry's own download or dependents ranking (sources in Task 15). Excluded: `awesome-*` lists, applications and CLIs that are not libraries, tutorials, books, archived or private repositories, fewer than 1,000 stars, a licence `license::known` does not accept, a repository with no documentation (fewer than 10 doc files besides README and examples, unless it has a `docsUrl`). Every entry is reviewed by reading it; the exclusions and why are in `seed/EXCLUDED.md`.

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
