# The Laravel Cloud build, measured

Cloud runs three build commands as a non-root user, with no `apt-get`, and cancels a build that passes **15 minutes**: `npm ci --audit false`, `npm run build`, `cargo build --release`. Cloud caches crates and compiled dependencies between builds of one environment on a best-effort basis ("an occasional build may start from scratch"), so the cold build has to fit on its own.

## Method

`scripts/cloud-build-time.sh cold|warm [--cpus N]` builds HEAD of this repository in `context9:m5-cloudbuild` (`deploy/cloud-build.Dockerfile`), built like Cloud's Rust build image from its documented base list: Debian bookworm, `rust:1-bookworm`'s toolchain (rustc 1.100.1, the stable of 2026-12-25), Node 22 LTS (the docs name no Node version) with npm and Yarn, `git curl ca-certificates gnupg zip unzip pkg-config cmake build-essential libssl-dev zlib1g-dev libpq-dev`, no clang, a non-root user, linux/arm64 (native on this Mac; Cloud runs Graviton). The container gets `--cpus N --memory 6g`, a fresh `CARGO_HOME`, a fresh target directory and a fresh npm cache; `warm` keeps the cargo home and target volumes of the previous `cold` and touches `src/main.rs` first. Each command is timed, peak memory is sampled from `docker stats` every 5 seconds, and the script checks that `target/release/context9-server list` runs. Raw logs: `$SCRATCH/context9-m5-buildtime/`. The commit built was `ecf2bfa`.

## Results

| Step | cold, 4 CPUs | warm, 4 CPUs | cold, 2 CPUs |
| --- | --- | --- | --- |
| `npm ci --audit false` | 2.8 s | 3.7 s | 3.2 s |
| `npm run build` | 0.5 s | 0.5 s | 0.5 s |
| `cargo build --release` | 129.2 s | 29.9 s | 232.3 s |
| **Total** | **132.5 s (2.2 min)** | **34.1 s (0.6 min)** | **236.0 s (3.9 min)** |
| Peak memory | 1,942 MiB | 1,460 MiB | 1,715 MiB |

(`npm ci` has no cache in either mode: a fresh npm cache is a stricter test than Cloud needs. 349 crates compile cold.)

**Verdict: a cold build fits with a wide margin.** At 2 CPUs it takes 3.9 minutes, a quarter of the limit, and the cargo step scales close to 1/CPUs (129 s to 232 s going from 4 to 2), so one CPU would take about 7 to 8 minutes, still inside it. The warm build, which Cloud tries to give, is about half a minute. Peak memory is under 2 GiB. No cut was needed, so none was tried (the brief's cuts apply when a cold build passes 13 minutes at 2 CPUs): no `CARGO_PROFILE_RELEASE_*` override, no `--bin`, no feature dropped. Cloud's build image may be slower per core than this Mac; the margin is almost four-fold.

## The toolchain

Cloud uses "recent stable", or the `rust-toolchain.toml` in the repository. The repository pins it: `channel = "1.101.0"`. Cloud's build cannot download a toolchain, so the pin must be the release its image has; deploy 5 failed on a `1.100` pin once Cloud's stable was 1.101.0, and the next Cloud bump needs the same one-line change. The self-host `Dockerfile` and the release workflow's Linux builds stay on `rust:1.100-bookworm` (there was no 1.101 image on 2026-12-26), where `rustup` downloads the pinned release. `Cargo.toml`'s `rust-version` stays 1.99, the oldest that compiles.

`profile = "minimal"` is rustc, cargo and the standard library; CI adds rustfmt and clippy itself. A pin that differs from the image's release costs a `rustup` install where downloading works: measured at 2 CPUs, fetching `rustup` and installing 1.99.0 minimal takes **10 seconds**. The timings above were measured on 1.100.

## The deploy step

The deploy command is `context9-server migrate --force`: Cloud runs it once per deploy, before the new version takes traffic, with a 15-minute limit, and a failure cancels the rollout. `scripts/check-deploy-step.sh` runs it against a scratch database (`context9_buildcheck` on the test Postgres, dropped afterwards) as `APP_ENV=production`:

```
first run:  30 migrations ran.
second run: No pending migrations found.
a failing migration: exit non-zero, as Cloud needs
```

The failing migration is `create_api_keys` run again on a database where `api_keys` exists. The rehearsal (Task 23) runs the same command as its one-shot `migrate` service. Migrations only go forward; a rollback redeploys earlier code and leaves the schema.

## What is unverified until a real deploy

- Cloud's builder CPU and memory: not documented. Measured at 4 and 2 CPUs with 6 GB; the build used under 2 GiB.
- Whether Cloud's dependency cache survives a build that times out (it does not matter at 4 minutes).
- Its Node version. Cloud's build ignores `.node-version` (its documentation offers a Node setting for Node applications only) and is taken to run Node 26; the timings above ran Node 22, and [NODE.md](../m7/NODE.md) shows 26 builds the same files. And whether `npm ci` there has the registry cache this run lacked.
- The speed of a Graviton core against this Mac's.
- Whether Cloud's runner honours `rust-toolchain.toml`'s `profile` (a missing component would fail the build at once, not slowly).

## Release builds

A `v*` tag runs `.github/workflows/release.yml`: `scripts/release-check.sh` and CI's checks, then `cargo build --release --locked` natively on Linux x86_64, Linux arm64 and macOS arm64, and a **draft** release with the tarballs and `SHA256SUMS`. The Linux ones are built in the self-host image's `rust:1.100-bookworm`, so they need glibc 2.36 or newer (Debian 12, Ubuntu 24.04). Run the server from the unpacked directory: it reads `.env`, `public/` and `resources/views/` there and makes `storage/` as it needs it (checked with a macOS tarball built locally). None of this is measured: the workflow has not run on GitHub yet.

**Running the release job again (owner only).** GitHub keeps the draft of a failed or repeated run. Delete the stale draft (`gh release delete <tag> --yes`, which keeps the tag) **before** re-running the release job, or the run fails or leaves a second draft for the same tag.
