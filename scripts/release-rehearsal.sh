#!/usr/bin/env bash
# Rehearse docs/RELEASING.md and .github/workflows/release.yml without GitHub. Everything happens
# in throwaway clones under $REHEARSAL_DIR, whose origin is a bare repository beside them; `gh` is
# a stub that records its arguments. The commands are read out of the two files, not repeated here.
#
#   scripts/release-rehearsal.sh [setup|verify|build|tag|stops]   (all of them, in that order)
#
# verify and build need DATABASE_URL (the tests wipe it). REHEARSAL_SEED_TARGET names a cargo
# target directory to clone as a starting cache (same volume).
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
scratch=${REHEARSAL_DIR:-${SCRATCH:-${TMPDIR:-/tmp}}/context9-m6-release}
tag=v0.1.0-rehearsal
export PATH="$scratch/stub:$PATH" RELEASE_ALLOW_BRANCH=1 CARGO_INCREMENTAL=0
export npm_config_cache=${npm_config_cache:-$scratch/npm-cache}
export CARGO_TARGET_DIR="$scratch/ci/target"
export GIT_AUTHOR_NAME=Rehearsal GIT_AUTHOR_EMAIL=rehearsal@example.invalid
export GIT_COMMITTER_NAME=Rehearsal GIT_COMMITTER_EMAIL=rehearsal@example.invalid

# The command of step $1 of RELEASING.md, with the rehearsal's tag and directory.
step_command() {
    # RELEASING.md's scratch directory, as its text spells it.
    local command release='${SCRATCH:-${TMPDIR:-/tmp}}/context9-release'
    command=$(awk -v step="$1" '
        /^## / { on = index($0, "## Step " step ": ") == 1 }
        on && /^```/ { if (fence) exit; fence = 1; next }
        fence' "$repo/docs/RELEASING.md")
    [ -n "$command" ] || { echo "no command for step $1" >&2; return 1; }
    command=${command//<tag>/$tag}
    command=${command//<prev>/\'\'}
    printf '%s\n' "${command//"$release"/$scratch/out}"
}

step() {
    local command
    command=$(step_command "$1")
    printf '\n--- RELEASING step %s\n$ %s\n' "$1" "$command"
    (cd "$scratch/work" && bash -c "$command" 2>&1)
    echo "[exit 0]"
}

# The `run` block of the workflow step named $1, run in the clone $2.
ci() {
    local script
    script=$(awk -v name="$1" '
        /^ *- / { if (found) exit; on = 0 } # both jobs have a "Build assets": the first is enough
        /^ *- name: / { on = substr($0, index($0, "name: ") + 6) == name; block = 0; next }
        block && (/^ *$/ || match($0, /[^ ]/) - 1 > depth) { print substr($0, depth + 5); next }
        { block = 0 }
        on && /^ *run: / {
            found = 1
            depth = match($0, /[^ ]/) - 1
            if (/run: \|$/) block = 1
            else { sub(/^ *run: /, ""); print }
        }' "$repo/.github/workflows/release.yml")
    [ -n "$script" ] || { echo "no workflow step named $1" >&2; return 1; }
    printf '\n--- release.yml: %s\n%s\n--- output\n' "$1" "$script"
    (cd "$scratch/$2" && bash -eo pipefail -c "$script" 2>&1)
    echo "[exit 0]"
}

setup() {
    [ ! -e "$scratch" ] || { echo "$scratch exists; delete it first" >&2; exit 1; }
    mkdir -p "$scratch/stub"
    cat >"$scratch/stub/gh" <<STUB
#!/usr/bin/env bash
# Stands in for gh: records each call; a release is a draft when it was created with --draft.
printf '%s\n' "\$*" >>"$scratch/gh-calls"
case "\$1 \$2" in
    'run list') case "\$*" in *'--workflow ci.yml'*) echo success ;; *) echo 1 ;; esac ;;
    'run watch' | 'release create') ;;
    'run view') cat "$scratch/dry-run-sha" ;;
    'release view') grep -q '^release create .* --draft ' "$scratch/gh-calls" && echo true || echo false ;;
    *) echo "gh stub: unexpected: \$*" >&2; exit 1 ;;
esac
STUB
    chmod +x "$scratch/stub/gh"

    git clone -q --no-hardlinks "$repo" "$scratch/work"
    git init -q --bare -b release-rehearsal "$scratch/origin.git"
    cd "$scratch/work"
    git remote set-url origin "$scratch/origin.git"
    git switch -q -c release-rehearsal "$(git -C "$repo" rev-parse m6-launch)"
    # The release check wants the tag to be the version, so the clone gets that version.
    for manifest in Cargo.toml crates/*/Cargo.toml; do
        sed -i.bak "s/^version = \".*\"/version = \"${tag#v}\"/" "$manifest" && rm "$manifest.bak"
    done
    cargo update -q --workspace --offline
    git commit -q -am "chore: version ${tag#v} for the rehearsal"
    git push -q -u origin release-rehearsal 2>&1
    git log --oneline -2
    git remote -v

    step 1
    step 2
    step 3
    step 4
}

verify() {
    git clone -q "$scratch/origin.git" "$scratch/ci"
    if [ -n "${REHEARSAL_SEED_TARGET:-}" ]; then
        cp -cR "$REHEARSAL_SEED_TARGET" "$CARGO_TARGET_DIR"
    fi
    export GITHUB_EVENT_NAME=workflow_dispatch GITHUB_OUTPUT="$scratch/github-output"
    # Not 'Install rustfmt and clippy': it prepares GitHub's runner, and this machine has no rustup.
    for name in 'Check the release' 'Check formatting' 'Lint' 'Build assets' 'Test' 'Typecheck' \
        'Lint and format'; do
        ci "$name" ci
    done
}

build() {
    export TAG=$tag TARGET
    [ -d "$scratch/ci" ] || git clone -q "$scratch/origin.git" "$scratch/ci" # verify was skipped
    # This build stands in for the dry run: what step 5 would save and GitHub would answer.
    echo 1 >"$scratch/out/run-id"
    git -C "$scratch/ci" rev-parse HEAD >"$scratch/dry-run-sha"
    TARGET=$(rustc -vV | sed -n 's/^host: //p')
    ci 'Build assets' ci
    ci 'Build binaries' ci
    ci 'Package' ci
    ci 'Checksums and notes' ci
    tar -tzf "$scratch/ci/dist/context9-$TAG-$TARGET.tar.gz" | awk -F/ 'NF < 4'

    # Step 6 as written, on the local build: one target of the three, so not its count of three.
    mkdir -p "$scratch/out/dry"
    cp -R "$scratch/ci/dist" "$scratch/out/dry/dist"
    local command
    command=$(step_command 6)
    command="(cd ${command#*&& (cd }" # without the download: the files are already there
    command=${command/-eq 3 ]/-eq 1 ]}
    printf '\n--- RELEASING step 6 (one tarball)\n$ %s\n' "$command"
    bash -c "$command" 2>&1
    echo "[exit 0]"
    step 7
}

tag_and_draft() {
    # The one push that leaves a clone for good; make sure where it goes.
    [ "$(git -C "$scratch/work" remote get-url --push origin)" = "$scratch/origin.git" ]

    # Step 8 when the dry run was of another commit: it must tag nothing.
    local command dry_run
    command=$(step_command 8)
    dry_run=$(cat "$scratch/dry-run-sha")
    echo 0000000000000000000000000000000000000000 >"$scratch/dry-run-sha"
    printf '\n--- RELEASING step 8, the dry run was of another commit\n$ %s\n' "$command"
    (cd "$scratch/work" && bash -c "$command" 2>&1) && exit 1
    [ -z "$(git -C "$scratch/work" tag -l "$tag")$(git -C "$scratch/origin.git" tag -l "$tag")" ]
    echo "[exit 1, no tag here or in the origin]"
    echo "$dry_run" >"$scratch/dry-run-sha"

    step 8
    git -C "$scratch/origin.git" tag -l

    # The tag run: a fresh checkout of the tag, with the build's files as the downloaded artifacts.
    git clone -q -b "$tag" "$scratch/origin.git" "$scratch/tag-run" 2>&1
    export TAG=$tag GITHUB_EVENT_NAME=push GITHUB_REF_NAME=$tag GITHUB_OUTPUT="$scratch/github-output"
    ci 'Check the release' tag-run
    cp -R "$scratch/ci/dist" "$scratch/tag-run/dist"
    ci 'Checksums and notes' tag-run
    ci 'Create the draft' tag-run
    step 9
    step 10
    printf '\n--- every call of the gh stub\n'
    cat "$scratch/gh-calls"
}

stops() {
    cd "$scratch/work"
    local command output
    command=$(step_command 3)
    printf '\n--- wrong tag\n$ %s\n' "${command/$tag/v9.9.9}"
    bash -c "${command/$tag/v9.9.9}" && exit 1
    echo "[exit 1]"

    touch stray
    printf '\n--- dirty tree\n$ %s\n' "$command"
    output=$(bash -c "$command") && exit 1
    printf '%s\n[exit 1]\n' "$output"
    printf '\n--- hand-off\nThe release of %s stopped. Diagnose before anything is run again.\n' "$tag"
    printf 'Step number: 3\nCommand: %s\nFull output: %s (exit 1)\n' "$command" "$output"
    printf 'git status:\n%s\ngit log -3:\n%s\n' "$(git status -sb)" "$(git log -3 --oneline)"
    printf 'Not done: steps 4 to 12. Nothing tagged, pushed or changed by me.\n'
    rm stray
}

case ${1:-all} in
    setup | verify | build | stops) "${1}" ;;
    tag) tag_and_draft ;;
    all) # one per line: in an && list, set -e would not stop inside them
        setup
        verify
        build
        tag_and_draft
        stops
        ;;
    *) echo "usage: release-rehearsal.sh [setup|verify|build|tag|stops]" >&2; exit 2 ;;
esac
