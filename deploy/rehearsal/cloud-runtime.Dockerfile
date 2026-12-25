# A runtime shaped like Laravel Cloud's Rust image (docs/m5/REHEARSAL.md): Debian bookworm with the
# base-images list, the release binary in /var/www/bin (on the PATH), the application in
# /workspace, a non-root user. The build stages are the repository Dockerfile's; BuildKit reuses
# its cache for them. Built by deploy/rehearse.sh:
#
#   docker buildx build --builder context9-m5-builder --load -t context9:m5-cloudlike \
#       -f deploy/rehearsal/cloud-runtime.Dockerfile .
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

FROM debian:bookworm-slim
# The tools of Cloud's image the app uses, with PostgreSQL's own client (18, as Cloud's) for pg_dump.
RUN apt-get update \
    && apt-get install -y --no-install-recommends git curl ca-certificates gnupg zip unzip gettext-base \
    && install -d /usr/share/postgresql-common/pgdg \
    && curl -fsSL -o /usr/share/postgresql-common/pgdg/apt.postgresql.org.asc https://www.postgresql.org/media/keys/ACCC4CF8.asc \
    && echo "deb [signed-by=/usr/share/postgresql-common/pgdg/apt.postgresql.org.asc] https://apt.postgresql.org/pub/repos/apt bookworm-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends postgresql-client-18 \
    && rm -rf /var/lib/apt/lists/*
RUN useradd --uid 10001 --user-group --create-home cloud && mkdir /workspace && chown cloud /workspace
COPY --from=build /usr/local/bin/context9-server /var/www/bin/context9-server
ENV PATH=/var/www/bin:$PATH
USER cloud
WORKDIR /workspace
COPY --from=build --chown=cloud /src/public public
COPY --from=build --chown=cloud /src/resources/views resources/views
COPY --from=assets --chown=cloud /src/public/build public/build
CMD ["context9-server"]
