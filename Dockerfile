# One release image for the server, the queue worker and the scheduler (compose profile `app`).
FROM rust:1.99-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --bin context9-server

FROM debian:bookworm-slim
# git 2.39 is above the 2.37 floor context9 needs to pin the address it checked.
RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /src/target/release/context9-server /usr/local/bin/context9-server
COPY --from=build /src/public public
RUN mkdir -p storage/logs storage/app
ENTRYPOINT ["context9-server"]
