# Releasing context9

A release is a `v*` tag on `main`. The tag runs `.github/workflows/release.yml`, which makes a **draft** release. Only the owner makes it public.

## Rules for the worker

- Do the steps in order, from the repository root, one command at a time, exactly as written.
- Replace `<tag>` with the tag the owner stated (for example `v0.1.0`) and `<prev>` with the previous release's tag, or `''` for the first release. Change nothing else.
- When the output or the exit code is not what **Expect** says, STOP. Do not retry, fix, or go on.
- Step 7 ends your work until the owner says `release it`.
- `/tmp` must be mounted.

## Step 1: choose the version

A person states the tag. It is `v` followed by the version in `Cargo.toml`.

**Run**

```sh
mkdir /tmp/context9-release && grep -m1 '^version' Cargo.toml
```

**Expect**: `version = "X"`, where `v` followed by X is exactly `<tag>`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 2: on main, clean and up to date

**Run**

```sh
git fetch origin && git status -sb
```

**Expect**: exactly one line, `## main...origin/main`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 3: the release check

**Run**

```sh
scripts/release-check.sh <tag>
```

**Expect**: `ok <tag>`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 4: the release notes

The command fails when the notes are empty, lack the `## <tag>` heading, or have a line over 300 characters. Read what it prints.

**Run**

```sh
scripts/release-notes.sh <prev> <tag> > /tmp/context9-release/notes.md && awk '{ print } length > 300 { long = 1 } $0 == "## <tag>" { head = 1 } END { exit long || !head }' /tmp/context9-release/notes.md
```

**Expect**: exit code 0, and the first line printed is `## <tag>`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 5: dry run on GitHub

A manual run builds everything and creates no release. It takes a while; let the command finish.

**Run**

```sh
gh workflow run release.yml -f dry_run=true --ref main && sleep 20 && gh run list --workflow release.yml --commit "$(git rev-parse HEAD)" --event workflow_dispatch --limit 1 --json databaseId --jq '.[0].databaseId' > /tmp/context9-release/run-id && gh run watch "$(cat /tmp/context9-release/run-id)" --exit-status && gh run view "$(cat /tmp/context9-release/run-id)"
```

**Expect**: exit code 0 (the run's conclusion is `success`), and under `ARTIFACTS` the name `dry-run` and three `context9-` targets.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 6: check the built files

**Run**

```sh
gh run download "$(cat /tmp/context9-release/run-id)" -n dry-run -D /tmp/context9-release/dry && cd /tmp/context9-release/dry/dist && [ "$(ls *.tar.gz | wc -l)" -eq 3 ] && shasum -a 256 -c SHA256SUMS && tar -xzf context9-<tag>-aarch64-apple-darwin.tar.gz && cd context9-<tag>-aarch64-apple-darwin && ./context9-server list > /dev/null && echo 'binary ok'
```

**Expect**: three lines ending `: OK`, then `binary ok`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 7: hand off to the owner

**Run**

```sh
cat /tmp/context9-release/notes.md && cd /tmp/context9-release/dry/dist && ls SHA256SUMS *.tar.gz
```

**Expect**: exit code 0: the notes, then `SHA256SUMS` and three `.tar.gz` files.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

Then send the owner that output, end with this sentence, and stop:

> Publishing is the owner's go: say `release it`.

## Step 8: tag and push

**OWNER GO REQUIRED.** Run this only after the owner has written `release it` in answer to step 7.

**Run**

```sh
scripts/release-check.sh <tag> && git tag -a <tag> -m <tag> && git push origin <tag>
```

**Expect**: `ok <tag>`, then a line containing `[new tag]` and `<tag> -> <tag>`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 9: watch the tag run

**Run**

```sh
sleep 20 && gh run watch "$(gh run list --workflow release.yml --branch <tag> --event push --limit 1 --json databaseId --jq '.[0].databaseId')" --exit-status
```

**Expect**: exit code 0.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 10: the release is a draft

**Run**

```sh
gh release view <tag> --json isDraft --jq .isDraft
```

**Expect**: `true`.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 11: the owner makes it public

Send the owner the address this prints. The owner opens it and presses **Publish release**. You never do, by any means. Wait until the owner says it is done.

**Run**

```sh
gh release view <tag> --json url --jq .url
```

**Expect**: one `https://github.com/...` address.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

## Step 12: verify

**Run**

```sh
gh release view <tag> --json isDraft,assets --jq '.isDraft, .assets[].name'
```

**Expect**: `false`, then `SHA256SUMS` and three `context9-<tag>-....tar.gz` names.

**If different**: STOP. Do not retry or fix. Send the Sonnet hand-off below.

Then delete `/tmp/context9-release`.

## Sonnet hand-off

Copy this, fill every field, send it, and do nothing else.

```
The release of <tag> stopped. Diagnose before anything is run again.
Step number:
Command:
Full output:
git status:
git log -3:
Not done:
```

## Running the release job again (not for the worker)

GitHub keeps the draft of a failed or repeated run. Delete the stale draft (`gh release delete <tag> --yes`, which keeps the tag) **before** re-running the release job, or the run fails or leaves a second draft for the same tag.

A rehearsal of these steps without GitHub: `scripts/release-rehearsal.sh`, recorded in `docs/m6/RELEASE-REHEARSAL.md`.
