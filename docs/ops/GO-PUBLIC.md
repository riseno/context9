# Making the repository public

**Performed by the owner only. Never executed by an agent.**

Do [LAUNCH.md](LAUNCH.md) first: the README points at the live server. Then these, in order. **Step 1 is the exception: decide it before LAUNCH step 1**, which pushes the first new commit.

## 1. The authors in history

Old commits carry the work address (16 on GitHub's `main` before the milestone 6 merge, 17 after it when you merge with another address, 18 if you keep the work address; more on other branches) and local paths. No secret was found. Choose one of the three options in [HISTORY-SCAN.md](../m6/HISTORY-SCAN.md#the-owners-options): leave it, add a `.mailmap`, or rewrite the history (which means deleting and re-creating the GitHub repository before it goes public).

- Set the address new commits and tags carry (`git config user.email <chosen-address>`, LAUNCH step 1). The machine's default is the work address.
- **Check:** your choice is made and, if it changes anything, done.

## 2. Scan a fresh clone

- **Who, where:** you, on your machine, with `gitleaks` installed. CI installs no gitleaks, so the history scan's test is skipped there and this run is the only one.

```shell
git clone git@github.com:riseno/context9.git context9-public-check
cd context9-public-check
scripts/history-scan.sh --repo git@github.com:riseno/context9.git
scripts/public-scan.sh --tree
```

- `--repo` with the remote's URL scans every branch and tag on GitHub. Without it the script clones this clone, which has only the default branch.
- **Check:** both exit 0. `history-patterns.txt` lists paths and the work address in old commits; it does not fail the scan and is what step 1 decided about.

## 3. Read what you are publishing

- `SECURITY.md`, `CODE_OF_CONDUCT.md`, `LICENSE`, `README.md`.
- **The live site does what the README says:** log in with GitHub, create an API key, and open `/submit`. If sign-in or submission is off, turn it on ([GO-LIVE.md](GO-LIVE.md), step 7) or reword the README.
- **CI is green on `main`**, the `audit` job and the container build included.

## 4. Repository settings, before visibility changes

- **Who, where:** you, the repository's Settings on GitHub.
- Turn on: Dependabot alerts; secret scanning with push protection; private vulnerability reporting; branch protection on `main` with CI required. Turn the wiki off.
- GitHub offers some of these only to public repositories on some plans (not checked here). Turn on any that is missing right after step 5: `SECURITY.md` and `/security/advisories/new` depend on private vulnerability reporting.

## 5. Flip visibility

```shell
gh repo edit riseno/context9 --visibility public --accept-visibility-change-consequences
```

- **Check:** the repository opens in a window where you are not signed in. Then go through step 4 again.

## 6. The first release

Follow [RELEASING.md](../RELEASING.md): dry run first, then the real tag; **you** press Publish. The release workflow has never run on GitHub (the rehearsal stubbed `gh` and built one platform), so expect to fix something on the dry run.

- **Check:** the release page shows `SHA256SUMS` and three archives.

## 7. context9 indexes its own docs

- **Who, where:** you, Cloud's Commands tab.

```shell
context9-server library:add riseno/context9
```

- **Check:** `/libraries/riseno/context9` answers a question about the API.

## 8. Funding

In this order, so no link points at a page that does not take money:

1. Enrol `riseno` in GitHub Sponsors with the four monthly tiers of `/sponsors`: $5 "Thank you" (our thanks), $25 "Supporter" (name on the page), $100 "Backer" (name and logo), $500 "Sponsor" (name, logo and a link).
2. Replace `replace-me@example.invalid` in `funding.json` with an address you want public. In the same commit, add this line to `scripts/public-scan.allow`, with that address in it, or `cargo test` (`tests/public_tree.rs`) fails: `^funding\.json:\d+: <address>$  # the public funding contact`. Run `scripts/public-scan.sh --tree` (exit 0), commit and push.
3. Add a "how to sponsor" link to `https://github.com/sponsors/riseno` on the `/sponsors` page (`resources/js/pages/Sponsors.tsx`), commit and deploy.
4. Fill the placeholders in [PITCH.md](../funding/PITCH.md) before sending it to anyone.

- **Check:** `https://github.com/sponsors/riseno` accepts a sponsor, and the repository shows a Sponsor button.

## 9. Announce

Your own text. None is drafted here.

## 10. The first week

- **Watch:** the issue forms, `/admin/queue` (submissions and takedown reports), `/admin/status`, OpenRouter's usage and balance, the Cloud bill against its limit.
- **If a secret is found after all:** rotate it at its source first ([RUNBOOK.md](RUNBOOK.md), "Rotate a secret"), and only then think about the history. A published secret is spent whatever the history says afterwards.
