#!/usr/bin/env bash
# Run before rust-cache in both CI and Preflight. The action includes
# RUSTUP_TOOLCHAIN in the key even when the installed Rust versions match.
set -eo pipefail

# Shared runners keep their managed toolchain. Hosted workers need
# neither the cross-platform targets nor the separate lint tools.
if [[ "$WORKER" != github-hosted ]]; then
  if [[ "$RUNNER_OS" == Linux ]]; then rustup target add x86_64-unknown-linux-musl; fi
  exit 0
fi
version=$(tr -d '\r' < rust-toolchain.toml | sed -n 's/^channel = "\([0-9.]*\)"$/\1/p')
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
targets=()
if [[ "$RUNNER_OS" == Linux ]]; then targets=(--target x86_64-unknown-linux-musl); fi
rustup toolchain install "$version" --profile minimal --no-self-update "${targets[@]}"
echo "RUSTUP_TOOLCHAIN=$version" >> "$GITHUB_ENV"
