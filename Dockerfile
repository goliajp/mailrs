# stage 1a: cargo-chef base image — cache layer for chef tool itself
FROM rust:1-trixie AS chef
RUN cargo install cargo-chef --locked --version ^0.1
WORKDIR /build
# The pinned toolchain, installed here so the cook below compiles with the
# same rustc as the build after it. The image's own default is newer, and
# the rustc version is part of every artifact's hash: cooking with it
# produced nothing the final build could reuse.
COPY rust-toolchain.toml ./
RUN rustup toolchain install

# stage 1b: planner — produces recipe.json describing the dep graph.
# This layer is cheap (no compile), but its output (recipe.json) is the
# cache key for the heavy cook stage below.
FROM chef AS planner
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates/ crates/
RUN cargo chef prepare --recipe-path recipe.json

# stage 1c: builder — first cooks all external deps (cached), then
# builds the workspace + mailrs-server (re-runs on any crate code change).
#
# Version is injected at build time from the git tag (e.g. v1.7.134 → 1.7.134).
# Repo's Cargo.toml stays at 0.0.0 (placeholder) so there's no bump commit on
# release; the real version lives only in the tag and the built artifact.
FROM chef AS rust-builder
# Cap parallel cargo jobs to bound peak build memory. The release
# profile uses fat LTO, whose link phase is memory-hungry; with the
# default job count = nproc, a many-core builder (self-hosted mini
# 14c / lx64 16c) fans out 14-16 concurrent LTO codegen jobs and the
# peak RSS blows past the mini's 16 GB OrbStack VM (buildkit transport
# drops) or gets rustc OOM-killed. GitHub-hosted runners have ~4 cores
# so they never hit this. 8 decouples memory from core count and still
# uses half of lx64's cores. Override at build time with
# --build-arg CARGO_BUILD_JOBS=N if a builder has more/less headroom.
ARG CARGO_BUILD_JOBS=8
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}

# Cook external deps — this layer is skipped entirely on builds where
# Cargo.toml/Cargo.lock are unchanged.
#
# One cook per package, selected exactly as the build below selects it.
# Each cargo invocation resolves dependency features for the packages it
# was given, so a whole-workspace cook builds a feature set no binary is
# built with, and the build below recompiled those dependencies anyway.
# Building the packages together instead would unify their features, which
# changes what ships: the receiver and webapi would pick up another
# package's TLS verifier features. `mailrs-parse-worker` is its own
# package for the same reason: the receiver, fastcore and the SQL core all
# run it, and built inside any one of their invocations it would carry
# that package's features.
# Preserve cooked dependencies in this immutable layer. Each source build
# gets its own target directory, including when release builds overlap.
COPY --from=planner /build/recipe.json recipe.json
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    for p in mailrs-fraud-lua mailrs-receiver mailrs-webapi mailrs-fastcore mailrs-parse-worker mailrs-backup mailrs-fetch mailrs-ops; do \
        cargo chef cook --release --recipe-path recipe.json -p "$p" --bins || exit 1; \
    done

# Now copy the real source. Layer below invalidates on any crate code
# change, but external deps stay cached above.
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates/ crates/

# The commit the image is built from. Every process reports it beside the
# version, so a container running some other binary than its tag says can
# be told apart (2026-07-15: tag 2.9.0, binary 0.0.5). Declared after
# the cook so a new commit does not throw away the cooked dependencies.
ARG VERSION=0.0.0
# CACHE_BUST (= the git ref/tag) is echoed into the version-sed layer
# below so buildx's GHA cache can NEVER reuse a stale Rust-builder
# layer across versions. Without it, buildx keyed the sed RUN on the
# literal command (`sed …$VERSION…`), not the substituted value, so a
# 0.0.5 test build's layer was served to the v2.9.0 build and shipped
# a 0.0.5 binary as 2.9.0 (2026-07-15 incident).
ARG CACHE_BUST=none
ARG GIT_COMMIT=
ENV MAILRS_BUILD_COMMIT=${GIT_COMMIT}

# Patch the workspace root version BEFORE cargo build so the resolver
# picks it up. Only the workspace.package.version line; member crates
# inherit via `version.workspace = true`.
RUN echo "cache-bust=$CACHE_BUST version=$VERSION commit=$GIT_COMMIT" \
    && sed -i "0,/^version = \".*\"/s//version = \"$VERSION\"/" Cargo.toml

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    cargo build --release -p mailrs-fraud-lua --bins \
    && cargo build --release -p mailrs-receiver --bins \
    && cargo build --release -p mailrs-webapi --bins \
    && cargo build --release -p mailrs-fastcore --bin mailrs-fastcore --bin mailrs-fastcore-sender --bin mailrs-fastcore-ocr --bin mailrs-bootstrap-admin \
    && cargo build --release -p mailrs-parse-worker --bin mailrs-parse-worker \
    && cargo build --release -p mailrs-backup --bin mailrs-backup \
    && cargo build --release -p mailrs-fetch --bin mailrs-fetch \
    && cargo build --release -p mailrs-ops --bin mailrs-ops \
    && cp /build/target/release/mailrs-fraud-check /usr/local/bin/mailrs-fraud-check \
    && cp /build/target/release/mailrs-receiver /usr/local/bin/mailrs-receiver \
    && cp /build/target/release/mailrs-webapi /usr/local/bin/mailrs-webapi \
    && cp /build/target/release/mailrs-fastcore /usr/local/bin/mailrs-fastcore \
    && cp /build/target/release/mailrs-fastcore-sender /usr/local/bin/mailrs-fastcore-sender \
    && cp /build/target/release/mailrs-bootstrap-admin /usr/local/bin/mailrs-bootstrap-admin \
    && cp /build/target/release/mailrs-fastcore-ocr /usr/local/bin/mailrs-fastcore-ocr \
    && cp /build/target/release/mailrs-parse-worker /usr/local/bin/mailrs-parse-worker \
    && cp /build/target/release/mailrs-backup /usr/local/bin/mailrs-backup \
    && cp /build/target/release/mailrs-fetch /usr/local/bin/mailrs-fetch \
    && cp /build/target/release/mailrs-ops /usr/local/bin/mailrs-ops

# stage 2: build frontend
# OCR models, fetched and checked against the sha256 in the manifest. Its
# own stage so the download is cached until the manifest changes.
FROM debian:trixie-slim AS ocr-models
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY crates/ocr/models.tsv /tmp/models.tsv
COPY scripts/fetch-ocr-models.sh /tmp/fetch-ocr-models.sh
RUN sh /tmp/fetch-ocr-models.sh /usr/share/mailrs/ocr /tmp/models.tsv

FROM oven/bun:1-debian AS web-builder

WORKDIR /build

COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile

COPY web/ ./
ARG VERSION=0.0.0
RUN WEB_VERSION="$VERSION" bun run build

# stage 3: runtime
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl libcap2-bin \
    && rm -rf /var/lib/apt/lists/*

# run as non-root user with EXPLICIT UID/GID 10001 so prod can chown
# host-bind-mounted secrets (certs, ACME) to a stable id. Without the
# explicit `-u/-g`, `useradd -r` picks the next free system uid (typically
# 999 on a stock debian:trixie-slim), which can shift between base-image
# versions and silently break bind-mount permissions (the v1.7.89 incident).
RUN groupadd -r -g 10001 mailrs && useradd -r -u 10001 -g mailrs -d /data -s /sbin/nologin mailrs

# The monolith (mailrs-server) is deliberately NOT built or shipped.
# Nothing runs it: every service in the prod compose file overrides the entrypoint to one of the four role binaries below.
# It was still the heaviest build step in this stage, because the spg
# feature pulls in the whole embedded SQL engine.
#
# The crate stays in the workspace and stays covered by cargo test: the
# pg/spg core mode is wanted later, just not as this fat process. When
# it comes back it should be a slim pg-core serving core-api — the same
# contract fastcore serves — rather than a second implementation of
# every protocol.
COPY --from=rust-builder /usr/local/bin/mailrs-fraud-check /usr/local/bin/mailrs-fraud-check
COPY --from=rust-builder /usr/local/bin/mailrs-receiver /usr/local/bin/mailrs-receiver
# Phase 3 (webapi split): same one-image-many-roles pattern. Idle unless
# the container's entrypoint is overridden to `mailrs-webapi`. Talks to
# the core via mailrs-core-api over HTTP — no PG access in this binary.
COPY --from=rust-builder /usr/local/bin/mailrs-webapi /usr/local/bin/mailrs-webapi
# Phase 8 (fastcore): kevy-backed core RPC. Idle until entrypoint is
# overridden to `mailrs-fastcore`. Listens on :3301 when started.
COPY --from=rust-builder /usr/local/bin/mailrs-fastcore /usr/local/bin/mailrs-fastcore
# The importer and backfill bins (mailrs-fastcore-migrate, -backfill-*)
# are not shipped: each opens its own embedded kevy beside the running
# fastcore's, which ran it out of memory. Maintenance runs through
# fastcore's own routes instead.
# Fastcore-native outbound SMTP sender. Drains mailrs:outbound:pending
# and delivers via MX + STARTTLS. Idle unless entrypoint is overridden
# to `mailrs-fastcore-sender`.
COPY --from=rust-builder /usr/local/bin/mailrs-fastcore-sender /usr/local/bin/mailrs-fastcore-sender
# The pg/spg lane's binaries (mailrs-pg-core, mailrs-pg-dump,
# mailrs-core-sync) are not in this image: nothing in production runs
# them, and deploy/Dockerfile.pg-core builds that lane's own image.
# Reads text in image and scanned-PDF attachments. fastcore starts one per
# attachment, so a hostile file can only take this process down.
COPY --from=rust-builder /usr/local/bin/mailrs-bootstrap-admin /usr/local/bin/mailrs-bootstrap-admin
COPY --from=rust-builder /usr/local/bin/mailrs-fastcore-ocr /usr/local/bin/mailrs-fastcore-ocr
COPY --from=rust-builder /usr/local/bin/mailrs-parse-worker /usr/local/bin/mailrs-parse-worker
COPY --from=rust-builder /usr/local/bin/mailrs-backup /usr/local/bin/mailrs-backup
COPY --from=rust-builder /usr/local/bin/mailrs-fetch /usr/local/bin/mailrs-fetch
# The ops daemon, and the healthcheck command of the roles without HTTP
# (`mailrs-ops check-alive`).
COPY --from=rust-builder /usr/local/bin/mailrs-ops /usr/local/bin/mailrs-ops
COPY --from=ocr-models /usr/share/mailrs/ocr /usr/share/mailrs/ocr
COPY LICENSE-MIT LICENSE-APACHE crates/fraud/data/jp-bank-names.NOTICE crates/ocr/models.tsv /usr/share/doc/mailrs/
COPY --from=web-builder /build/dist /opt/mailrs/web

# Grant the binary capability to bind privileged ports (< 1024) so it
# can listen on 25 / 110 / 143 / 465 / 587 / 993 / 995 while running as
# the non-root mailrs user. Without this, mailrs's bind fallback shifts
# every privileged listener to <port+1000> (e.g. SMTP 25 → 1025) and
# external mail traffic stops landing. Discovered in v1.7.91 cutover.
# the receiver binary binds the privileged SMTP ports (25 / 465 / 587)
# as the front door, so it needs this capability.
RUN setcap 'cap_net_bind_service=+ep' /usr/local/bin/mailrs-receiver

# create data directories with correct ownership
RUN mkdir -p /data/maildir /data/acme /certs && chown -R mailrs:mailrs /data

# default env vars
# MAILRS_KEVY_URL is not set here: the compose file gives each process the
# shared kevy-server (kevy://kevy-server:6379), and a process started
# without one has no session, queue or side-state store to run against.
ENV MAILRS_HOSTNAME=mx.mailrs.local \
    MAILRS_MAILDIR=/data/maildir \
    MAILRS_PORT=25 \
    MAILRS_SUBMISSION_PORT=587 \
    MAILRS_SMTPS_PORT=465 \
    MAILRS_WEB_STATIC_DIR=/opt/mailrs/web \
    MAILRS_ACME_DIR=/data/acme

EXPOSE 25 80 110 587 465 143 993 995 3100 4190

VOLUME ["/data", "/certs"]

# No image-wide HEALTHCHECK: the roles listen on different ports or on
# none, so each compose service declares its own.
HEALTHCHECK NONE

USER mailrs

# Every role sets its own entrypoint in compose; this default only
# decides what a bare `docker run` of the image does. It used to be the
# monolith, which is no longer shipped. mailrs-webapi is the closest
# thing to a sensible default: it is the public entry point and the one
# role the image HEALTHCHECK above matches.
ARG VERSION=0.0.0
ARG GIT_COMMIT=
LABEL io.mailrs.management.restore-passkeys="reenroll" \
      io.mailrs.management.after-restore="1" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${GIT_COMMIT}"
ENTRYPOINT ["mailrs-webapi"]
