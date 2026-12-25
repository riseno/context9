# Measures what Laravel Cloud's build costs (scripts/cloud-build-time.sh), shaped like its Rust build
# image: Debian bookworm, today's stable Rust, Node and Yarn, the base-images list, no clang, a
# non-root user, linux/arm64 (Cloud runs Graviton). The Cloud docs name no Node version: 22 LTS.
#
#   docker buildx build --builder context9-m5-builder --load -t context9:m5-cloudbuild \
#       -f deploy/cloud-build.Dockerfile deploy
FROM rust:1-bookworm AS rust
FROM node:22-bookworm AS node

FROM debian:bookworm
RUN apt-get update \
    && apt-get install -y --no-install-recommends git curl ca-certificates gnupg zip unzip pkg-config \
        cmake build-essential libssl-dev zlib1g-dev libpq-dev \
    && rm -rf /var/lib/apt/lists/*
COPY --from=rust /usr/local/cargo /usr/local/cargo
COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
COPY --from=node /opt/yarn-* /opt/yarn
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
    && ln -s /opt/yarn/bin/yarn /usr/local/bin/yarn
ENV RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:$PATH
RUN useradd --create-home --uid 10001 builder && mkdir -p /workspace/target /cargo-home && chown -R builder /workspace /cargo-home
USER builder
WORKDIR /workspace
ENV CARGO_HOME=/cargo-home
