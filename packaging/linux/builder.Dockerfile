# SPDX-License-Identifier: GPL-3.0-or-later
#
# Build environment of the Linux release artifacts (docs/development/build.md#linux-release-artifacts).
# Debian 11 gives the minimum glibc of the artifacts (2.31). The base image is pinned by digest, the
# packages by a snapshot.debian.org date and the Rust toolchain by version, so the environment can be
# built again after the distribution has left the normal mirrors.
FROM debian:bullseye-slim@sha256:e5b6442dd2e9684cf5e87d8338b5968f3b348636fc0be6d7850a381e3731a2bd

ARG SNAPSHOT=20260824T000000Z
ARG RUST_VERSION=1.100.0
ARG RUSTUP_VERSION=1.28.2
ARG RUSTUP_SHA256=20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c

ENV RUSTUP_HOME=/usr/local/rustup \
    RUSTUP_TOOLCHAIN=1.100.0 \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

# The snapshot is read over plain HTTP until ca-certificates is installed; apt checks the signatures.
RUN printf '%s\n' \
      "deb http://snapshot.debian.org/archive/debian/${SNAPSHOT} bullseye main" \
      "deb http://snapshot.debian.org/archive/debian-security/${SNAPSHOT} bullseye-security main" \
      "deb http://snapshot.debian.org/archive/debian/${SNAPSHOT} bullseye-updates main" \
      > /etc/apt/sources.list \
 && dpkg --add-architecture arm64 \
 && apt-get -o Acquire::Check-Valid-Until=false -o Acquire::Retries=5 update \
 && apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      build-essential ca-certificates cmake curl pkg-config bzip2 xz-utils libudev-dev \
      crossbuild-essential-arm64 libudev-dev:arm64

RUN curl -fsSL -o /tmp/rustup-init \
      "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/x86_64-unknown-linux-gnu/rustup-init" \
 && echo "${RUSTUP_SHA256}  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init \
 && CARGO_HOME=/usr/local/cargo /tmp/rustup-init -y --no-modify-path --profile minimal \
      --default-toolchain "${RUST_VERSION}" --target aarch64-unknown-linux-gnu \
 && rm /tmp/rustup-init
