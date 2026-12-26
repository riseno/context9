# The release rehearsal, 2026-12-26

`scripts/release-rehearsal.sh` follows `docs/RELEASING.md` and runs the `run:` blocks of `.github/workflows/release.yml`, read out of those two files, in throwaway clones under `$SCRATCH/context9-m6-release`. The only remote there is a bare repository in the same directory, and `gh` is a stub that records its arguments. **Nothing published, nothing pushed to GitHub.** The real repository got no tag and no remote.

All five phases (`setup`, `verify`, `build`, `tag`, `stops`) in one run. `DATABASE_URL` pointed at the test Postgres and `REHEARSAL_SEED_TARGET` at a copy of a warm cargo cache. The clone's version was set to `0.1.0-rehearsal`, because the release check wants the tag to be the version.

## What it did not cover

- Anything on GitHub: `gh workflow run`, the artifact download, the real draft, the owner's button (steps 5, 11, 12; steps 9 and 10 ran against the stub, so step 10's `true` shows only that the draft was created with `--draft`).
- The Linux builds. One target, the host's, so step 6 ran without its download and counting one tarball, not three.
- `rustup component add rustfmt clippy`: it prepares GitHub's runner, and this machine has no rustup.
- Step 2's expected line names `main`; the rehearsal is on `release-rehearsal` with `RELEASE_ALLOW_BRANCH=1`.

## What it changed

- `cargo fmt --all --check` failed on the new test in the first pass; fixed and the rehearsal started again.
- The workflow has two steps named `Build assets`, and the script ran both; it now takes the first.
- Review: step 8 now tags only the commit the dry run built (the stub answers `gh run view`; the other case is shown below), and steps 6 and 7 `cd` in a subshell.
- `cargo test` failed in `verify`: a test's git repository took the `GIT_AUTHOR_*` and `GIT_COMMITTER_*` that the script exports. Tests now drop the caller's `GIT_*` variables and git config.
- Step 7's `ls` also listed the folder step 6 unpacks; it now names the files.

## Steps 1 to 4

```
4afe8af chore: version 0.1.0-rehearsal for the rehearsal
9756350 fix(test): isolate test git repositories from the caller's environment
origin	$SCRATCH/context9-m6-release/origin.git (fetch)
origin	$SCRATCH/context9-m6-release/origin.git (push)

--- RELEASING step 1
$ mkdir "$SCRATCH/context9-m6-release/out" && grep -m1 '^version' Cargo.toml
version = "0.1.0-rehearsal"
[exit 0]

--- RELEASING step 2
$ git fetch origin && git status -sb
## release-rehearsal...origin/release-rehearsal
[exit 0]

--- RELEASING step 3
$ scripts/release-check.sh v0.1.0-rehearsal && gh run list --workflow ci.yml --commit "$(git rev-parse HEAD)" --event push --limit 1 --json conclusion --jq '.[0].conclusion'
ok v0.1.0-rehearsal
success
[exit 0]

--- RELEASING step 4
$ scripts/release-notes.sh '' v0.1.0-rehearsal > "$SCRATCH/context9-m6-release/out/notes.md" && awk '{ print } length > 300 { long = 1 } $0 == "## v0.1.0-rehearsal" { head = 1 } END { exit long || !head }' "$SCRATCH/context9-m6-release/out/notes.md"
## v0.1.0-rehearsal

[... 286 commit lines left out ...]

Full list: `git log v0.1.0-rehearsal`
[exit 0]
```

## The workflow's `verify` job

`cargo test --workspace`: 1040 passed, 0 failed, 4 ignored (its output is left out). Long outputs are cut to their last lines.

```
--- release.yml: Check the release
if [ "$GITHUB_EVENT_NAME" = push ]; then
    tag=$GITHUB_REF_NAME
    export RELEASE_TAG_PUSHED=1
else
    tag=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
fi
scripts/release-check.sh "$tag"
printf 'tag=%s\n' "$tag" >> "$GITHUB_OUTPUT"
--- output
ok v0.1.0-rehearsal
[exit 0]

--- release.yml: Check formatting
cargo fmt --all --check
--- output
[exit 0]

--- release.yml: Lint
cargo clippy --workspace --all-targets -- -D warnings
--- output
[...]
    Checking context9-parser v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/context9-parser)
    Checking context9-core v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/context9-core)
    Checking laravel-crawler v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/laravel-crawler)
   Compiling context9 v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci)
    Checking context9-cli v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/context9-cli)
    Finished `dev` profile [unoptimized] target(s) in 19.98s
[exit 0]

--- release.yml: Build assets
npm ci && npm run build
--- output
[...]
public/build/assets/Home-D17BeFne.js          3.10 kB │ gzip:   1.22 kB
public/build/assets/Account-CBQV1tTp.js       4.87 kB │ gzip:   1.64 kB
public/build/assets/Show-C6Uscke2.js          4.88 kB │ gzip:   1.58 kB
public/build/assets/Queue-D8Z7FstT.js         5.61 kB │ gzip:   1.65 kB
public/build/assets/app-D8F2mpCq.js         360.89 kB │ gzip: 112.47 kB

✓ built in 565ms
[exit 0]

--- release.yml: Typecheck
npm run types:check
--- output

> types:check
> tsc --noEmit

[exit 0]

--- release.yml: Lint and format
npm run check
--- output

> check
> vp check

pass: All 23 files are correctly formatted (94ms, 18 threads)
pass: Found no warnings, lint errors, or type errors in 22 files (1.6s, 18 threads)
[exit 0]
```

## The workflow's `build` job, the tarball, steps 6 and 7

```
--- release.yml: Build assets
npm ci && npm run build
--- output
[...]
public/build/assets/Queue-D8Z7FstT.js         5.61 kB │ gzip:   1.65 kB
public/build/assets/app-D8F2mpCq.js         360.89 kB │ gzip: 112.47 kB

✓ built in 921ms
[exit 0]

--- release.yml: Build binaries
cargo build --release --locked --target "$TARGET" -p context9 -p context9-cli
--- output
[...]
   Compiling context9-core v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/context9-core)
   Compiling laravel-crawler v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/laravel-crawler)
   Compiling context9-cli v0.1.0-rehearsal ($SCRATCH/context9-m6-release/ci/crates/context9-cli)
    Finished `release` profile [optimized] target(s) in 1m 00s
[exit 0]

--- release.yml: Package
name=context9-$TAG-$TARGET
mkdir -p "stage/$name/resources" dist
cp "target/$TARGET/release/context9-server" "target/$TARGET/release/context9" \
    LICENSE README.md .env.example "stage/$name/"
cp -R public "stage/$name/"
cp -R resources/views "stage/$name/resources/"
tar -czf "dist/$name.tar.gz" -C stage "$name"
cd dist && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256"
--- output
[exit 0]

--- release.yml: Checksums and notes
(cd dist && cat ./*.sha256 > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
previous=$(git describe --tags --abbrev=0 --match 'v*' 'HEAD^' 2>/dev/null || true)
scripts/release-notes.sh "$previous" "$TAG" > notes.md
--- output
context9-v0.1.0-rehearsal-aarch64-apple-darwin.tar.gz: OK
[exit 0]
```

```
context9-v0.1.0-rehearsal-aarch64-apple-darwin/
context9-v0.1.0-rehearsal-aarch64-apple-darwin/LICENSE
context9-v0.1.0-rehearsal-aarch64-apple-darwin/context9
context9-v0.1.0-rehearsal-aarch64-apple-darwin/resources/
context9-v0.1.0-rehearsal-aarch64-apple-darwin/README.md
context9-v0.1.0-rehearsal-aarch64-apple-darwin/public/
context9-v0.1.0-rehearsal-aarch64-apple-darwin/context9-server
context9-v0.1.0-rehearsal-aarch64-apple-darwin/.env.example
context9-v0.1.0-rehearsal-aarch64-apple-darwin/public/llms.txt
context9-v0.1.0-rehearsal-aarch64-apple-darwin/public/favicon.ico
context9-v0.1.0-rehearsal-aarch64-apple-darwin/public/robots.txt

--- RELEASING step 6 (one tarball)
$ (cd "$SCRATCH/context9-m6-release/out/dry/dist" && [ "$(ls *.tar.gz | wc -l)" -eq 1 ] && shasum -a 256 -c SHA256SUMS && tar -xzf context9-v0.1.0-rehearsal-aarch64-apple-darwin.tar.gz && cd context9-v0.1.0-rehearsal-aarch64-apple-darwin && ./context9-server list > /dev/null && echo 'binary ok')
context9-v0.1.0-rehearsal-aarch64-apple-darwin.tar.gz: OK
binary ok
[exit 0]

--- RELEASING step 7
$ cat "$SCRATCH/context9-m6-release/out/notes.md" && (cd "$SCRATCH/context9-m6-release/out/dry/dist" && ls SHA256SUMS *.tar.gz)
## v0.1.0-rehearsal

[... 286 commit lines left out ...]

Full list: `git log v0.1.0-rehearsal`
SHA256SUMS
context9-v0.1.0-rehearsal-aarch64-apple-darwin.tar.gz
[exit 0]
```

## Steps 8 to 10: the tag, the tag run and the draft

The push goes to the bare repository. `is not a commit!` is git's note on cloning an annotated tag.

```
--- RELEASING step 8, the dry run was of another commit
$ [ "$(git rev-parse HEAD)" = "$(gh run view "$(cat "$SCRATCH/context9-m6-release/out/run-id")" --json headSha --jq .headSha)" ] && scripts/release-check.sh v0.1.0-rehearsal && git tag -a v0.1.0-rehearsal -m v0.1.0-rehearsal && git push origin v0.1.0-rehearsal
[exit 1, no tag here or in the origin]

--- RELEASING step 8
$ [ "$(git rev-parse HEAD)" = "$(gh run view "$(cat "$SCRATCH/context9-m6-release/out/run-id")" --json headSha --jq .headSha)" ] && scripts/release-check.sh v0.1.0-rehearsal && git tag -a v0.1.0-rehearsal -m v0.1.0-rehearsal && git push origin v0.1.0-rehearsal
ok v0.1.0-rehearsal
To $SCRATCH/context9-m6-release/origin.git
 * [new tag]         v0.1.0-rehearsal -> v0.1.0-rehearsal
[exit 0]
v0.1.0-rehearsal
warning: refs/tags/v0.1.0-rehearsal eff923e967468bcd493e66616e03a4a9bb5dc691 is not a commit!
[... git's detached HEAD advice ...]

--- release.yml: Check the release
if [ "$GITHUB_EVENT_NAME" = push ]; then
    tag=$GITHUB_REF_NAME
    export RELEASE_TAG_PUSHED=1
else
    tag=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
fi
scripts/release-check.sh "$tag"
printf 'tag=%s\n' "$tag" >> "$GITHUB_OUTPUT"
--- output
ok v0.1.0-rehearsal
[exit 0]

--- release.yml: Checksums and notes
(cd dist && cat ./*.sha256 > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
previous=$(git describe --tags --abbrev=0 --match 'v*' 'HEAD^' 2>/dev/null || true)
scripts/release-notes.sh "$previous" "$TAG" > notes.md
--- output
context9-v0.1.0-rehearsal-aarch64-apple-darwin.tar.gz: OK
[exit 0]

--- release.yml: Create the draft
gh release create "$TAG" --draft --verify-tag --notes-file notes.md dist/*.tar.gz dist/SHA256SUMS
--- output
[exit 0]

--- RELEASING step 9
$ sleep 20 && gh run watch "$(gh run list --workflow release.yml --branch v0.1.0-rehearsal --commit "$(git rev-parse HEAD)" --event push --limit 1 --json databaseId --jq '.[0].databaseId')" --exit-status
[exit 0]

--- RELEASING step 10
$ gh release view v0.1.0-rehearsal --json isDraft --jq .isDraft
true
[exit 0]

--- every call of the gh stub
run list --workflow ci.yml --commit 4afe8afc904303f16444667c3b16f30b7bfbdc4e --event push --limit 1 --json conclusion --jq .[0].conclusion
run view 1 --json headSha --jq .headSha
run view 1 --json headSha --jq .headSha
release create v0.1.0-rehearsal --draft --verify-tag --notes-file notes.md dist/context9-v0.1.0-rehearsal-aarch64-apple-darwin.tar.gz dist/SHA256SUMS
run list --workflow release.yml --branch v0.1.0-rehearsal --commit 4afe8afc904303f16444667c3b16f30b7bfbdc4e --event push --limit 1 --json databaseId --jq .[0].databaseId
run watch 1 --exit-status
release view v0.1.0-rehearsal --json isDraft --jq .isDraft
```

## The two STOP cases and the hand-off

The hand-off is filled in as a worker would send it.

```
--- wrong tag
$ scripts/release-check.sh v9.9.9 && gh run list --workflow ci.yml --commit "$(git rev-parse HEAD)" --event push --limit 1 --json conclusion --jq '.[0].conclusion'
STOP: tag v9.9.9 is not v0.1.0-rehearsal, the version in Cargo.toml
[exit 1]

--- dirty tree
$ scripts/release-check.sh v0.1.0-rehearsal && gh run list --workflow ci.yml --commit "$(git rev-parse HEAD)" --event push --limit 1 --json conclusion --jq '.[0].conclusion'
STOP: the tree is not clean
[exit 1]

--- hand-off
The release of v0.1.0-rehearsal stopped. Diagnose before anything is run again.
Step number: 3
Command: scripts/release-check.sh v0.1.0-rehearsal && gh run list --workflow ci.yml --commit "$(git rev-parse HEAD)" --event push --limit 1 --json conclusion --jq '.[0].conclusion'
Full output: STOP: the tree is not clean (exit 1)
git status:
## release-rehearsal...origin/release-rehearsal
?? stray
git log -3:
4afe8af chore: version 0.1.0-rehearsal for the rehearsal
9756350 fix(test): isolate test git repositories from the caller's environment
79eaeaf docs(ops): the address count after the merge, and stop on a failed fast-forward
Not done: steps 4 to 12. Nothing tagged, pushed or changed by me.
```
