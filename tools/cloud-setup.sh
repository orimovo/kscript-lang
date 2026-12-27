#!/usr/bin/env bash
# Setup script for Claude Code cloud environments, for kscript-lang and
# kscript-libraries. Paste this file into the "Setup script" box of the
# environment at claude.ai/code. See tools/cloud-setup.md.
set -Eeuo pipefail

# The libraries build services/ and registry/ with this one.
libraries_rust=1.91.1
lang_raw=https://raw.githubusercontent.com/orimovo/kscript-lang/main
kscript_root=/opt/kscript

step=start
fail() { printf 'cloud setup failed: %s\n' "$*" >&2; exit 1; }
trap 'printf "cloud setup failed in step: %s (line %s)\n" "$step" "$LINENO" >&2' ERR
say() { step=$*; printf '== %s\n' "$*"; }
fetch() { curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 --max-time 120 -o "$2" "$1"; }

main() {
    [ "$(uname -s)" = Linux ] || fail "this is for a Linux cloud machine"
    [ "$(id -u)" = 0 ] || fail "run as root"
    [ "$(uname -m)" = x86_64 ] || fail "expected x86_64"
    temp=$(mktemp -d)
    trap 'rm -rf -- "$temp"' EXIT

    say "system packages"
    # Build tools, what the tests start, and valgrind for tools/growth.py.
    local wanted=(build-essential ca-certificates curl git jq pkg-config python3 openssl libpq-dev valgrind
        desktop-file-utils libegl1 libgl1 libgl1-mesa-dri libglib2.0-bin libxcursor1 libxi6
        libxkbcommon-x11-0 xauth xclip xdotool xvfb)
    command -v redis-server >/dev/null || wanted+=(redis-server)
    compgen -G '/usr/lib/postgresql/*/bin/initdb' >/dev/null || wanted+=(postgresql)
    local missing=() package
    for package in "${wanted[@]}"; do
        dpkg-query -W -f='${Status}' "$package" 2>/dev/null | grep -q 'ok installed' || missing+=("$package")
    done
    if [ "${#missing[@]}" != 0 ]; then
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        apt-get install -y -qq --no-install-recommends "${missing[@]}" >/dev/null
    fi

    say "Rust"
    export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
    if ! command -v rustup >/dev/null; then
        local init=https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init
        fetch "$init" "$temp/rustup-init"
        fetch "$init.sha256" "$temp/rustup-init.sha256"
        (cd "$temp" && printf '%s  rustup-init\n' "$(cut -d' ' -f1 rustup-init.sha256)" | sha256sum -c --quiet)
        chmod 700 "$temp/rustup-init"
        "$temp/rustup-init" -y --default-toolchain none --profile minimal
        local tool
        for tool in "${CARGO_HOME:-$HOME/.cargo}"/bin/*; do ln -sf "$tool" /usr/local/bin/; done
    fi
    fetch "$lang_raw/rust-toolchain.toml" "$temp/rust-toolchain.toml"
    local rust
    rust=$(sed -n 's/^channel = "\([0-9.]*\)"$/\1/p' "$temp/rust-toolchain.toml")
    [ -n "$rust" ] || fail "no toolchain channel in rust-toolchain.toml"
    rustup toolchain install "$rust" --profile minimal --component rustfmt,clippy --target x86_64-unknown-linux-musl,aarch64-apple-darwin
    rustup toolchain install "$libraries_rust" --profile minimal
    # Outside a clone there is no rust-toolchain.toml to choose one.
    rustup default >/dev/null 2>&1 || rustup default "$rust"

    say "cargo-nextest"
    fetch "$lang_raw/tools/nextest.py" "$temp/nextest.py"
    local nextest
    nextest=$(sed -n 's/^VERSION = "\([0-9.]*\)"$/\1/p' "$temp/nextest.py")
    [ -n "$nextest" ] || fail "no version in tools/nextest.py"
    if ! cargo nextest --version 2>/dev/null | grep -qF "cargo-nextest $nextest "; then
        # The release archive, checked against its pinned digest. The GitHub
        # proxy of a session may refuse other repositories: then build it.
        python3 -I "$temp/nextest.py" ||
            cargo "+$rust" install cargo-nextest --locked --force --version "$nextest"
    fi
    local built="${CARGO_HOME:-$HOME/.cargo}/bin/cargo-nextest"
    [ ! -x "$built" ] || ln -sf "$built" /usr/local/bin/cargo-nextest

    say "kscript"
    # install.sh names the newest release and checks every download.
    fetch "$lang_raw/install.sh" "$temp/install.sh"
    local version
    version=$(sed -n 's/^ *version=\([0-9][0-9A-Za-z.-]*\)$/\1/p' "$temp/install.sh")
    [ -n "$version" ] || fail "no version in install.sh"
    if ! "$kscript_root/bin/kscript" --version 2>/dev/null | grep -qwF "$version"; then
        sh "$temp/install.sh" --root "$kscript_root" ||
            fail "kscript $version did not install. Add both kscript-lang and kscript-libraries to the session."
    fi
    ln -sf "$kscript_root/bin/kscript" /usr/local/bin/kscript

    say "check"
    rustc "+$rust" --version
    rustc "+$libraries_rust" --version
    cargo nextest --version
    kscript --version
    redis-server --version
    echo "cloud setup done"
}

main "$@"
