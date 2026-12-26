# Seed rehearsal

## `seed:check` on the committed list (2026-12-26)

Run it before seeding production. It only reads the host's API; it writes nothing to the database.

```
$ GITHUB_TOKEN=$(gh auth token) laravel seed:check
300 entries, 0 stale.
```

Exit 0, 5 min 24 s. No entry needed fixing, so `seed/libraries.json` is unchanged.

The failing path, checked against GitHub with a one-entry list (`--file`) naming a renamed repository:

```
┌───────────────┬────────────────────────┐
│ Repository    ┆ Change                 │
╞═══════════════╪════════════════════════╡
│ facebook/jest ┆ renamed to jestjs/jest │
└───────────────┴────────────────────────┘
1 entries, 1 stale.
```

Exit 1.
