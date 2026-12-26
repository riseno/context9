# Dependency audit

Run on 2026-12-26 against the committed `Cargo.lock` (438 crates), with cargo-deny 0.22.3 and cargo-audit 0.23.0. CI's `audit` job runs both on pull requests and on pushes to `main`, `master` and `0.x`; nothing runs them on a schedule.

```sh
cargo install --locked cargo-deny cargo-audit
cargo deny check   # deny.toml; all features on
cargo audit
```

## Results

Both exit 0. No crate was upgraded and `Cargo.lock` is unchanged.

| Check | Result |
| --- | --- |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok`; 10 `duplicate` warnings |
| `cargo audit` | no vulnerabilities; 1 allowed warning (below) |

## Advisories

`deny.toml` ignores nothing, refuses yanked crates and fails on an unsound notice for any crate (`unsound = "all"`), not only a direct dependency.

RUSTSEC-2024-0449, `unsafe-libyaml` 0.2.11 is unmaintained: a notice, not a vulnerability, with no fixed release. Only `serde_yaml`, a dev-dependency the deploy tests use, pulls it in, so no binary holds it. `cargo audit` prints it as a warning; `cargo deny` does not report it, because by default it reports unmaintained crates only when the workspace depends on them directly. Revisit by 2027-06-26.

## Licences

`deny.toml` allows what the graph needs and no more. None is copyleft.

| Licence | Note |
| --- | --- |
| MIT, Apache-2.0, BSD-3-Clause, ISC, Zlib, Unicode-3.0 | permissive |
| Apache-2.0 WITH LLVM-exception | `winx`; Apache-2.0 with an added permission |
| CDLA-Permissive-2.0 | `webpki-roots` and `webpki-root-certs`: Mozilla's root certificates, a permissive data licence |

`cargo deny list` also shows 0BSD, BSL-1.0, CC0-1.0, MIT-0, Unlicense and LGPL-2.1-or-later. Each is one choice of a multi-licensed crate that an allowed licence also covers, so none is allowed here. The LGPL one is `r-efi` (MIT OR Apache-2.0 OR LGPL-2.1-or-later), used under MIT or Apache-2.0.

## Bans and sources

A second version of a crate warns and does not fail: the duplicates come from upstream crates. Only crates.io is a source; any other registry or git repository fails.

## CI actions

- `EmbarkStudios/cargo-deny-action@v2` (2.1.5 when written, which runs cargo-deny 0.22.2, not the 0.22.3 used here).
- `rustsec/actions/cargo-audit-install`, then `cargo audit`. `rustsec/audit-check` is end-of-life and archived. Its successor has no release tags, so the job pins a commit, and pins cargo-audit to 0.23.0. It needs no token and no write permission.
