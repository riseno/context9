# History scan and author check

Run `scripts/history-scan.sh` (needs `gitleaks`; this run used 8.30.1). It scans a fresh clone of
the repository: every branch and tag, merge commits against their first parent, commit messages
and annotated tags. A committed `.gitleaksignore` or `gitleaks:allow` comment has no effect. The rules are gitleaks' own plus those of [`.gitleaks.toml`](../../.gitleaks.toml).

## Secrets

Run on 2026-12-26: **no finding**, in changes, commit messages or annotated tags. So there is no allowlist: no test
fixture in the history trips a rule. A scan of every local ref, including the tool checkpoint refs
that a clone does not take, with gitleaks' own rules, also found nothing.

Limits:

- The Laravel Cloud token rule assumes the `number|secret` shape; no documentation that was
  available confirms it.
- gitleaks reads text: it does not look inside binary files.
- The test of the script is skipped where gitleaks is not installed, CI included.

## What is not secret but is in old commits

The tree was scrubbed of paths, names and notes about one machine; old commits keep them. The scan
counts what `scripts/public-scan.sh`'s patterns match in history (211 lines, mostly local volume
and repository paths) and lists them in `history-patterns.txt`. It does not fail on them. Among
them: the work address written out in one commit's version of the M6 plan under `docs/superpowers/`.

## Authors and committers

The script prints the literal identities; they are not written here. Both use the owner's name.
Author and committer counts are the same.

| Identity | All branches and tags | Of which on `m6-launch` | Of which on GitHub's `main` |
|---|---:|---:|---:|
| personal Gmail address | 249 | 249 | 204 |
| work address, on an employer's domain | 18 | 17 | 16 |

Counts include the commit that adds this file. The one work-address commit outside `m6-launch` is an
embedding spike, on `context9-embed-eval`, `context9-m1` and `context9-m2`. The tags `m1` to `m3`
reach work-address commits too.

A full clone or a `--mirror` push of this machine's repository also carries the workspace tool's
checkpoint refs, under two placeholder identities of its own. Push branches and tags by name.

## The owner's options

Option 3 was taken on 2026-12-26, both files included. The tables and counts above describe the history before it. Deleting and re-creating the GitHub repository is still to do ([GO-PUBLIC.md](../ops/GO-PUBLIC.md), step 1).

**1. Leave it.** Nothing changes. The work address is public on the commits above and in the old
version of the plan, and stays associated with the project.

**2. Add a `.mailmap`.** `git shortlog`, `git log` (with mailmap on, the default) and `git blame`
show the personal address for the old commits. The commits themselves do not change:
`git log --no-mailmap`, `git cat-file -p` and patch downloads still show the work address. The
`.mailmap` file itself publishes both addresses side by side, and `scripts/public-scan.sh` fails on
it until they are allowed. No commit id changes.

**3. Rewrite with `git filter-repo`.** On a fresh clone (`git clone --no-local`; filter-repo refuses
the default local one):

```sh
git filter-repo --mailmap <mailmap-file> --replace-text <replacements-file>
```

with `<personal address> <work address>` in the first file (kept outside the repository) and
`<work address>==><personal address>` in the second. `--mailmap` alone rewrites who authored and
committed, not the address inside the old plan. Every commit id from the first changed commit on
changes, so ids quoted in documents and messages may no longer resolve, and other clones and
worktrees must be made again. GitHub can keep serving old commits by id after a force push, so the
GitHub repository must be deleted and re-created, then pushed, before it goes public.

After a rewrite, the owner:

1. runs `scripts/history-scan.sh --repo <rewritten clone>` and checks that the work address is in
   neither table and not in `history-patterns.txt`;
2. runs `cargo test` and `scripts/public-scan.sh --tree` in the rewritten clone;
3. pushes only branches and tags to the new repository.
