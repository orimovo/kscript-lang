#!/usr/bin/env bash
# The try before the tag, Linux only: archives built from ONE commit of main, then installed and tried.
# usage: bash trial/before-tag.sh [COMMIT]          (default: origin/main now)
#   OLD=0.16.0 NEW=0.17.0
#   ONLY="linux-x64 linux-arm64"
#   TRY_WORK=DIR        where to work (default: a new folder in /tmp)
#   TRY_PUBLIC_KEY=...  publisher public key, if you have it. Without it the build does not
#                       check signatures.
#   SYSTEM=IMAGE        image for the tries (default: Debian 12)
#   USE_DIST=DIR        use DIR/kscript-setup-<system>-{dev,prod}, build nothing
# Publishes nothing, tags nothing, pushes nothing.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P)
repo=$(git -C "$here" rev-parse --show-toplevel)
old=${OLD:-0.16.0}
new=${NEW:-0.17.0}
only=${ONLY:-linux-x64}
builder=rust:1.95-slim-bookworm
system=${SYSTEM:-debian:bookworm-slim}

git -C "$repo" fetch -q origin
commit=$(git -C "$repo" rev-parse --verify "${1:-origin/main}^{commit}")
echo "COMMIT $commit"
git -C "$repo" merge-base --is-ancestor "$commit" origin/main || git -C "$repo" merge-base --is-ancestor "$commit" origin/feat/release-0.17.0 || { echo "Not a commit of main" >&2; exit 1; }

work=${TRY_WORK:-$(mktemp -d /tmp/kscript-try.XXXXXX)}
mkdir -p "$work"
work=$(cd "$work" && pwd -P)
mkdir -p "$work/src" "$work/scripts" "$here/results"
result=$here/results/before-tag-$(date +%Y%m%d-%H%M%S)-${commit:0:8}.txt
git -C "$repo" archive "$commit" | tar -x -C "$work/src"
cp "$here/lib.sh" "$here/try.sh" "$work/src/uninstall.sh" "$work/scripts/"
tag=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["tag"])' "$work/src/catalogue.json")

{
    echo "COMMIT $commit"
    echo "catalogue $tag, $old to $new, $(date -u +%FT%TZ)"
    echo "work $work"
    echo "Linux tries on $system"
} | tee "$result"

# What Cut release does to the commit: the five version files, nothing else.
current=$(cd "$work/src" && python3 -B tools/cut_release.py --current)
if [ -z "${USE_DIST:-}" ]; then
    if [ "$current" != "$new" ]; then
        (cd "$work/src" && python3 -B tools/cut_release.py --version="$new" --write >/dev/null)
        echo "version raised $current -> $new in the copy, as Cut release would" | tee -a "$result"
    fi
    (cd "$work/src" && python3 -B tools/catalogue.py fetch --output target)
    echo "publisher key: $([ -n "${TRY_PUBLIC_KEY:-}" ] && echo given || echo 'NOT given')" | tee -a "$result"
else
    echo "setups from $USE_DIST, nothing built here" | tee -a "$result"
fi

features=host,fmt,mcp,lsp,debug,ide,fast-build

build_linux() { # DIR PLATFORM DOCKER_ARCH
    docker run --rm --platform "linux/$3" -v "$1:/src" -w /src \
        -e "KSCRIPT_CATALOGUE_PUBLIC_KEY=${TRY_PUBLIC_KEY:-}" -e RUSTUP_TOOLCHAIN=1.95.0 \
        -e "FEATURES=$features" -e "PLATFORM=$2" "$builder" bash -euc '
        apt-get update -qq && apt-get install -y -qq --no-install-recommends python3 ca-certificates >/dev/null
        if [ "$PLATFORM" = linux-x64 ]; then
            musl=x86_64-unknown-linux-musl
            rustup target add $musl
            cargo build --locked --release --no-default-features --bin kscript --target $musl
            python3 -B tools/dist.py --bin-dir target/$musl/release --output dist --production --target $musl
            export KSCRIPT_FAST_TARGET=$musl
        else
            cargo build --locked --release --no-default-features --bin kscript
            python3 -B tools/dist.py --bin-dir target/release --output dist --production
        fi
        cargo build --locked --release --features "$FEATURES" --bins
        python3 -B tools/dist.py --bin-dir target/release --output dist
        python3 -B tests/installer/smoke.py --dist dist'
}

failed=0
for platform in $only; do
    echo | tee -a "$result"
    echo "== $platform" | tee -a "$result"
    case $platform in
        linux-x64) arch=amd64 ;;
        linux-arm64) arch=arm64 ;;
        *) echo "Unknown system $platform" >&2; exit 1 ;;
    esac
    if [ -n "${USE_DIST:-}" ]; then
        dist=$(cd "$USE_DIST" && pwd -P)
    else
        rm -rf "$work/src-$platform"
        cp -R "$work/src" "$work/src-$platform"
        dist=$work/src-$platform/dist
        log=$work/build-$platform.log
        build_linux "$work/src-$platform" "$platform" "$arch" > "$log" 2>&1 && built=0 || built=$?
        if [ "$built" != 0 ]; then
            { echo "FAIL  build and installer smoke test (exit $built), log $log"; tail -n 15 "$log"; } | tee -a "$result"
            failed=1
            continue
        fi
        echo "PASS  build and installer smoke test" | tee -a "$result"
    fi
    setup=kscript-setup-$platform-dev
    signed=0
    [ -z "${TRY_PUBLIC_KEY:-}" ] || signed=1
    docker run --rm --platform "linux/$arch" -v "$dist:/dist:ro" -v "$work/scripts:/scripts:ro" \
        -e SCRIPTS=/scripts -e T=/t -e SETUP="/run/setup" -e SETUP_PROD="/run/setup-prod" \
        -e OLD="$old" -e NEW="$new" -e PLATFORM="$platform" -e CATALOG_TAG="$tag" -e SIGNED="$signed" \
        "$system" sh -c "
            apt-get update -qq && apt-get install -y -qq --no-install-recommends curl ca-certificates >/dev/null || exit 1
            mkdir -p /t /run && cp /dist/$setup /run/setup && cp /dist/kscript-setup-$platform-prod /run/setup-prod
            chmod 755 /run/setup /run/setup-prod
            exec sh /scripts/try.sh" 2>&1 | tee -a "$result" || failed=1
done
echo | tee -a "$result"
echo "RESULT $([ "$failed" = 0 ] && echo PASS || echo FAIL) for $commit" | tee -a "$result"
echo "written to $result"
exit "$failed"
