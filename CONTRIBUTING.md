# Contributing

Issues and pull requests are welcome. For anything larger than a fix, open an issue first so we can agree on the approach. Report a vulnerability privately: [SECURITY.md](SECURITY.md). Everyone here follows the [code of conduct](CODE_OF_CONDUCT.md).

## Set up

You need Rust 1.99 or newer, Node (the version in `.node-version`), git 2.37 or newer and Docker.

```shell
cp .env.example .env && cargo run -- key:generate
docker compose up -d --wait
npm ci && npm run build
cargo test --workspace
```

The tests run against the Postgres in `DATABASE_URL` and wipe that database. The web tests render pages from `public/build`, so build the frontend first. The [README](README.md#self-host-in-five-minutes) covers running the server.

## Before a pull request

```shell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm run types:check && npm run check   # when resources/js changes
```

Add a test for the behaviour you change, keep the change focused, and use a conventional commit subject (`fix: …`, `feat: …`, `docs: …`). Migrations only go forward. [AGENTS.md](AGENTS.md) describes the layout and conventions. Contributions are licensed under the [MIT licence](LICENSE).
