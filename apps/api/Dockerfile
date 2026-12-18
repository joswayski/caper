# syntax=mirror.gcr.io/docker/dockerfile:1

FROM mirror.gcr.io/library/rust:1.99-bookworm AS builder

RUN apt-get update \
    && apt-get install --yes --no-install-recommends lld \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY apps/api/Cargo.toml apps/api/Cargo.toml
COPY apps/api/src apps/api/src
COPY apps/api/build.rs apps/api/build.rs
COPY apps/api/migrations apps/api/migrations
COPY shared/api shared/api
COPY shared/messages shared/messages
COPY shared/permissions shared/permissions

RUN --mount=type=cache,id=caper-api-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=caper-api-cargo-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=caper-api-target,target=/build/target \
    CARGO_INCREMENTAL=0 \
    RUSTFLAGS="-C link-arg=-fuse-ld=lld" \
    cargo build --locked --release --package caper-api \
    && mkdir -p /out \
    && cp /build/target/release/caper-api /out/caper-api

FROM mirror.gcr.io/library/debian:bookworm-slim AS api

RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates ffmpeg libimage-exiftool-perl util-linux \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 caper \
    && useradd --uid 10001 --gid caper --no-create-home --shell /usr/sbin/nologin caper

COPY --from=builder /out/caper-api /usr/local/bin/caper-api

USER 10001:10001
EXPOSE 3001
ENTRYPOINT ["/usr/local/bin/caper-api"]
