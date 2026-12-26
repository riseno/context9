# One release image for the server, the queue worker and the scheduler (compose profile `app`).
# `--build-arg CARGO_BUILD_JOBS=4` caps the Rust build on a small machine.
FROM node:22-bookworm-slim AS assets
WORKDIR /src
COPY package.json package-lock.json .npmrc ./
RUN npm ci
COPY vite.config.ts tsconfig.json ./
COPY resources resources
RUN npm run build

FROM rust:1.100-bookworm AS build
ARG CARGO_BUILD_JOBS
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --bin context9-server \
    && cp target/release/context9-server /usr/local/bin/

# The tools the server runs: git for indexing, and pg_dump (18, not older than the server), gpg and
# curl for `backup:run`. PostgreSQL's own repository, as Debian's bookworm client is version 15.
FROM debian:bookworm-slim AS runtime-tools
# git 2.39 is above the 2.37 floor context9 needs to pin the address it checked.
RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates curl gnupg \
    && install -d /usr/share/postgresql-common/pgdg \
    && curl -fsSL -o /usr/share/postgresql-common/pgdg/apt.postgresql.org.asc https://www.postgresql.org/media/keys/ACCC4CF8.asc \
    && echo "deb [signed-by=/usr/share/postgresql-common/pgdg/apt.postgresql.org.asc] https://apt.postgresql.org/pub/repos/apt bookworm-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends postgresql-client-18 \
    && rm -rf /var/lib/apt/lists/*

FROM runtime-tools
RUN useradd --uid 10001 --user-group --no-create-home --home-dir /var/lib/context9 context9
WORKDIR /app
COPY --from=build /usr/local/bin/context9-server /usr/local/bin/context9-server
COPY --from=build /src/public public
COPY --from=build /src/resources/views resources/views
COPY --from=build /src/seed seed
COPY --from=assets /src/public/build public/build
RUN mkdir -p storage/logs storage/app /var/lib/context9/ingest \
    && chown -R context9:context9 storage /var/lib/context9
USER context9
ENTRYPOINT ["context9-server"]
