#!/bin/sh
# The final call runs only after this entire function has been read.
install_kscript() (
    set -eu
    fail() { printf 'kscript install failed: %s\n' "$*" >&2; exit 1; }
    version=0.1.1
    base="https://github.com/orimovo/kscript-lang/releases/download/v$version"
    profile=dev
    for arg in "$@"; do
        case "$arg" in --production) profile=prod ;; esac
    done
    case $(uname -s) in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        *) fail "Unsupported operating system" ;;
    esac
    case $(uname -m) in
        x86_64|amd64) cpu=x64 ;;
        aarch64|arm64) cpu=arm64 ;;
        *) fail "Expected an x64 or ARM64 processor" ;;
    esac
    asset="kscript-setup-$os-$cpu-$profile"
    umask 077
    temp=$(mktemp -d "${TMPDIR:-/tmp}/kscript.XXXXXXXX") || fail "Cannot create a temporary directory"
    trap 'rm -rf -- "$temp"' EXIT
    trap 'exit 1' HUP INT TERM
    download() {
        if command -v curl >/dev/null 2>&1; then
            curl -q -fsSL --proto '=https' --proto-redir '=https' --max-time 120 --max-filesize "$2" -o "$temp/$1" "$base/$1"
        elif command -v wget >/dev/null 2>&1; then
            wget --https-only --timeout=60 --tries=2 -qO "$temp/$1" "$base/$1"
        else
            fail "Use the standalone $asset from $base if curl and wget are unavailable"
        fi
        [ "$(wc -c < "$temp/$1")" -le "$2" ] || fail "Oversized $1"
    }
    download SHA256SUMS 65536
    expected=
    while read -r hash name; do
        [ "$name" = "$asset" ] || continue
        [ -z "$expected" ] || fail "Duplicate SHA256SUMS entry"
        case "$hash" in *[!0-9a-f]*) fail "Invalid SHA256SUMS" ;; esac
        [ "${#hash}" = 64 ] || fail "Invalid SHA256SUMS"
        expected=$hash
    done < "$temp/SHA256SUMS"
    [ -n "$expected" ] || fail "Missing SHA256SUMS entry for $asset"
    download "$asset" 33554432
    if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum < "$temp/$asset")
    elif command -v shasum >/dev/null 2>&1; then
        digest=$(shasum -a 256 < "$temp/$asset")
    elif command -v openssl >/dev/null 2>&1; then
        digest=$(openssl dgst -sha256 -r < "$temp/$asset")
    else
        fail "Cannot verify SHA-256. Use the standalone download on a host with a checksum tool."
    fi
    [ "${digest%% *}" = "$expected" ] || fail "SHA-256 mismatch for $asset"
    chmod 700 "$temp/$asset"
    "$temp/$asset" "$@"
)
install_kscript "$@"
