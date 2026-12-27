# Node on Laravel Cloud

**Decision: the build runs on whatever Node Cloud picks, taken to be 26, and `engines` allows it.** Cloud's build ignores `.node-version` and `.nvmrc`: its documentation (read 2026-12-27) offers a Runtime setting for Node applications only, detected by `package-lock.json`, and this is a Rust application. The first boot built with Node 26. No build was run on Cloud for this page.

## Measured (2026-12-27, commit `edb5d56`)

`npm ci --audit false && npm run build`, npm downloads cached on the Mac after the first run, fresh in each container.

| Where | Command | `node -v` in the build | Exit | Time |
| --- | --- | --- | --- | --- |
| macOS arm64 | plain | v26.8.2 | 0 | 3.1 s, 3.4 s |
| macOS arm64 | under `node@22` | **v26.8.2** | 0 | 4.0 s, 3.4 s |
| macOS arm64 | under `node@22`, `--ignore-scripts=false` | v22.24.0 | 0 | 6.8 s (downloads Node), 4.7 s |
| `node:26-bookworm-slim` | plain | v26.15.1 | 0 | 2.6 s |
| `node:26-bookworm-slim` | under `node@22` | **v26.15.1** | 0 | 3.3 s |
| `node:26-bookworm-slim` | under `node@22`, `--ignore-scripts=false` | v22.24.0 | 0 | 9.0 s |
| `node:22-bookworm-slim` | plain | v22.24.0 | 0 | 3.9 s |

Every run wrote the same `public/build`: `manifest.json` has SHA-256 `13e6ced464af6c7995457b41c9262f898b91010ddc388ab6187d17744238a2cb`, and the sorted hashes of all files hash to `f929db1c554cb26aeabf63e099642164d1ca0e0b21e968026af5eb8ddcd5cb95`.

## Why the build does not run under `node@22`

"Under `node@22`" is `npm exec --yes --package=node@22 -- sh -c '...'`. The npm package `node` fetches its binary in a `preinstall` script, and this repository's `.npmrc` sets `ignore-scripts=true`, so the command silently runs on the Node already there. It works with `--ignore-scripts=false` (and `npm ci --ignore-scripts=true` inside), which runs a third-party package's install script in the production build and adds a download, for identical files.

## Deployer

Open the environment's General Settings and record below whether a Node version (Runtime) is offered. If it is, 22 or 26 both work.

- Offered on Cloud: not yet looked at.
