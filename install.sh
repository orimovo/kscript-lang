#!/bin/sh
# The final call runs only after this entire function has been read.
install_kscript() (
    set -eu
    unset candidate
    fail() { printf 'kscript install failed: %s\n' "$*" >&2; exit 1; }
    version=0.23.0
    # Release candidates that no final release has ended, oldest first.
    libraries=https://github.com/orimovo/kscript-libraries/releases
    # The catalogue that each release was tested with, the final one and then the
    # newest candidate. cut_release.py copies them from catalogue.json.
    pinned_tag=catalog/1391.1
    pinned_sha256=ad7ae3e4a19329ad34c7a7e072dfd4a685a8e2a99fa35761bafdd8674e12e468
    candidate_tag=catalog/1356.1
    candidate_sha256=8579157e0971eaae31e4544dfe2f6d8afb4cb6785cd467391e9fa6e85ad632e6
    profile=dev
    developer=
    no_modify_path=
    root=
    tag=
    rc=
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --production) profile=prod ;;
            --developer) developer=yes ;;
            --rc) rc=yes ;;
            --no-modify-path) no_modify_path=yes ;;
            --root)
                [ -z "$root" ] && [ -n "${2:-}" ] || fail "--root requires one directory"
                case "$2" in --*) fail "--root requires a directory" ;; esac
                root=$2
                shift ;;
            --libraries-tag)
                [ -z "$tag" ] || fail "Duplicate --libraries-tag"
                tag=${2:-}
                case "$tag" in
                    catalog/*) number=${tag#catalog/} ;;
                    *) fail "Expected --libraries-tag catalog/NUMBER.NUMBER" ;;
                esac
                case "$number" in
                    *[!0-9.]*|.*|*.|*.*.*) fail "Invalid libraries tag" ;;
                    *.*) ;;
                    *) fail "Invalid libraries tag" ;;
                esac
                shift ;;
            -h|--help)
                echo "Usage: install.sh [--rc] [--root DIR] [--no-modify-path] [--production | [--developer] [--libraries-tag catalog/NUMBER.NUMBER]]"
                echo "Use --developer to add kscript/ide and install the editor extension."
                echo "Use --rc for the newest release candidate, when one is newer than $version."
                echo "Use --no-modify-path to skip shell startup changes. Custom roots always skip them."
                exit 0 ;;
            *) fail "Unexpected argument $1" ;;
        esac
        shift
    done
    if [ "$profile" = prod ] && [ -n "$developer$tag" ]; then
        fail "--production cannot be combined with --developer or --libraries-tag"
    fi
    release=$version
    # The last candidate line wins, and the lines are oldest first.
    if [ -n "$rc" ]; then
        if [ -z "${candidate:-}" ]; then
            echo "No release candidate is newer than $version. Installing $version."
        else
            printf '%s\n' "$candidate" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+-(alpha|beta|rc)\.[0-9]+' ||
                fail "Invalid release candidate line"
            release=$candidate
            pinned_tag=$candidate_tag
            pinned_sha256=$candidate_sha256
        fi
    fi
    base="https://github.com/orimovo/kscript-lang/releases/download/v$release"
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
    command -v curl >/dev/null 2>&1 ||
        fail "Install curl, or use the standalone $asset from $base"
    download() {
        curl -q -fsSL --proto '=https' --proto-redir '=https' --max-time 120 --max-filesize "$2" -o "$temp/$1" "$base/$1"
        [ "$(wc -c < "$temp/$1")" -le "$2" ] || fail "Oversized $1"
    }
    verified() {
        expected=
        while read -r hash name; do
            [ "$name" = "$1" ] || continue
            [ -z "$expected" ] || fail "Duplicate SHA256SUMS entry"
            case "$hash" in *[!0-9a-f]*) fail "Invalid SHA256SUMS" ;; esac
            [ "${#hash}" = 64 ] || fail "Invalid SHA256SUMS"
            expected=$hash
        done < "$temp/SHA256SUMS"
        [ -n "$expected" ] || fail "Missing SHA256SUMS entry for $1"
        download "$1" "$2"
        if command -v sha256sum >/dev/null 2>&1; then
            digest=$(sha256sum < "$temp/$1")
        elif command -v shasum >/dev/null 2>&1; then
            digest=$(shasum -a 256 < "$temp/$1")
        elif command -v openssl >/dev/null 2>&1; then
            digest=$(openssl dgst -sha256 -r < "$temp/$1")
        else
            fail "Cannot verify SHA-256. Use the standalone download on a host with a checksum tool."
        fi
        [ "${digest%% *}" = "$expected" ] || fail "SHA-256 mismatch for $1"
    }
    download SHA256SUMS 65536
    verified "$asset" 33554432
    if [ "$profile" = prod ]; then
        set -- --production
    else
        base="$libraries/download/${tag:-$pinned_tag}"
        download SHA256SUMS 65536
        verified kscript-libraries-v1.json 16777216
        # verified leaves the digest it checked the file against in $expected.
        [ -n "$tag" ] || [ "$expected" = "$pinned_sha256" ] ||
            fail "The library catalogue does not match $pinned_tag"
        verified kscript-ide.vsix 131072
        # A signed catalogue lists its index and signature. The CLI verifies them.
        if grep -q '  kscript-registry-v1.json$' "$temp/SHA256SUMS"; then
            verified kscript-registry-v1.json 16384
            verified kscript-registry-v1.sig 64
        fi
        for list in rights-v1:262144 rights-v2:262144 withdrawn-v1:262144 packages-v1:4194304; do
            name=kscript-${list%:*}.json
            if grep -q "  $name\$" "$temp/SHA256SUMS"; then
                verified "$name" "${list#*:}"
            fi
        done
        # The developer profile has the services of its catalogue. Setup takes
        # them by a variable, which the setup of an earlier release ignores.
        unset KSCRIPT_SETUP_SERVICES
        services=kscript-services-$os-$cpu
        if grep -q "  $services\$" "$temp/SHA256SUMS"; then
            verified "$services" 33554432
            export KSCRIPT_SETUP_SERVICES="$temp/$services"
        fi
        # The libraries, which setup puts in the store. The installed kscript
        # checks them against the signed index, so a lost download only means
        # that they come on first use.
        unset KSCRIPT_SETUP_BUNDLE
        bundle=kscript-bundle-v1.zip
        if [ -f "$temp/kscript-registry-v1.json" ] && grep -q "\"$bundle\"" "$temp/kscript-registry-v1.json"; then
            if curl -q -fsSL --proto '=https' --proto-redir '=https' --max-time 300 --max-filesize 33554432 \
                -o "$temp/$bundle" "$base/$bundle" && [ "$(wc -c < "$temp/$bundle")" -le 33554432 ]; then
                export KSCRIPT_SETUP_BUNDLE="$temp/$bundle"
            else
                echo "The libraries could not be downloaded. They come on first use or with kscript update."
            fi
        fi
        set -- --catalog "$temp/kscript-libraries-v1.json" --editor "$temp/kscript-ide.vsix"
        if [ -n "$developer" ]; then set -- "$@" --developer; fi
    fi
    if [ -n "$root" ]; then set -- "$@" --root "$root"; fi
    if [ -n "$no_modify_path" ]; then set -- "$@" --no-modify-path; fi
    chmod 700 "$temp/$asset"
    "$temp/$asset" "$@"
)
install_kscript "$@"
