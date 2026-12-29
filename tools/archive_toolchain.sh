#!/usr/bin/env bash
# Run before rust-cache in both CI and Preflight. The action includes
# RUSTUP_TOOLCHAIN in the key even when the installed Rust versions match.
set -eo pipefail

# Shared runners keep their managed toolchain. Hosted workers install
# only the targets and components needed by their own job.
if [[ "$WORKER" != github-hosted ]]; then
  if [[ "$RUNNER_OS" == Linux ]]; then rustup target add x86_64-unknown-linux-musl; fi
  exit 0
fi
version=$(tr -d '\r' < rust-toolchain.toml | sed -n 's/^channel = "\([0-9.]*\)"$/\1/p')
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
extra=()
if [[ "$RUNNER_OS" == Linux ]]; then extra=(--target x86_64-unknown-linux-musl); fi
if [[ "${1:-}" == --lint ]]; then extra+=(--component rustfmt --component clippy); fi
rustup toolchain install "$version" --profile minimal --no-self-update "${extra[@]}"
echo "RUSTUP_TOOLCHAIN=$version" >> "$GITHUB_ENV"
