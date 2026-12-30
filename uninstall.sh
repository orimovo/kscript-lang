#!/bin/sh
# Read the whole function before acting, including when piped to sh.
uninstall_kscript() (
    set -eu
    PATH=/usr/bin:/bin
    LC_ALL=C
    export PATH LC_ALL
    umask 077
    fail() { printf 'kscript uninstall failed: %s\n' "$*" >&2; exit 1; }
    root=
    modify_path=yes
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --root)
                [ -z "$root" ] || fail "Duplicate --root"
                case ${2:-} in ''|--*) fail "--root requires a directory" ;; esac
                root=$2
                modify_path=no
                shift ;;
            --no-modify-path) modify_path=no ;;
            -h|--help)
                echo "Usage: uninstall.sh [--root DIR] [--no-modify-path]"
                echo "Remove managed KScript files. Custom roots always skip PATH edits."
                exit 0 ;;
            *) fail "Unexpected argument $1" ;;
        esac
        shift
    done

    # Check every directory component, including dangling links. Never use a
    # path supplied by the marker, installed CLI or a sourced startup file.
    safe_directory() (
        case "$1/" in */../*|*[[:cntrl:]]*) return 1 ;; /*) ;; *) return 1 ;; esac
        dir=
        rest=${1#/}/
        while [ -n "$rest" ]; do
            dir=$dir/${rest%%/*}
            [ ! -L "$dir" ] || return 1
            rest=${rest#*/}
        done
    )
    regular() {
        [ -f "$1" ] && [ ! -L "$1" ] &&
            [ -n "$(find "$1" -prune -type f -links 1 -print)" ]
    }
    case "$root" in
        ''|'~'/*)
            case ${HOME:-} in /*) ;; *) fail "Cannot find home directory. Use --root DIR." ;; esac
            [ -n "$root" ] || root=.kscript
            root=$HOME/${root#'~/'} ;;
        '~') fail "Refusing home directory" ;;
        /*) ;;
        *) root=$(pwd -P)/$root ;;
    esac
    safe_directory "$root" || fail "Refusing linked or unsafe root $root"
    [ -e "$root" ] || { echo "KScript is already absent."; exit 0; }
    [ -d "$root" ] || fail "Invalid root $root"
    root=$(cd -P "$root" && pwd -P)
    if [ "$root" -ef / ] || [ "$root" -ef "${HOME:-/}" ]; then fail "Unsafe root $root"; fi
    bin=$root/bin
    lock=$root/.kscript-setup
    mkdir "$lock" || fail "Cannot acquire setup lock $lock. After an interrupted setup it can hold your own files: look inside and move them out before you delete it."
    temp=
    trap 'if [ -n "$temp" ]; then rm -f "$temp"; fi; rmdir "$lock"' EXIT
    trap 'exit 1' HUP INT TERM
    [ ! -L "$bin" ] || fail "Refusing linked directory $bin"
    if [ -e "$bin" ] && [ ! -d "$bin" ]; then fail "Invalid directory $bin"; fi

    marker=$bin/.kscript-install
    set -- "$bin/kscript" "$bin/kscript-fmt" "$bin/kscript-css" "$bin/kscript-libraries-v1.json" "$bin/kscript-ide.vsix" \
        "$bin/kscript-registry-v1.json" "$bin/kscript-registry-v1.sig" "$bin/kscript-rights-v1.json"
    # Only a developer setup installs the services.
    [ ! -f "$bin/kscript-libraries-v1.json" ] || set -- "$@" "$bin/kscript-services"
    for file in "$marker" "$@"; do
        if [ -e "$file" ] || [ -L "$file" ]; then
            regular "$file" || fail "Refusing linked or invalid file $file"
            [ -f "$marker" ] || fail "Refusing unmanaged files in $bin"
        fi
    done
    [ -f "$marker" ] || { echo "KScript is already absent."; exit 0; }
    # setup.rs writes a stable or prerelease version and one newline.
    if ! [ "$(wc -c < "$marker")" -le 64 ] ||
        ! IFS= read -r version < "$marker" ||
        ! printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$' ||
        ! printf '%s\n' "$version" | cmp -s - "$marker"; then
        fail "Invalid install marker $marker"
    fi

    # Match only the complete block written by tools/setup/path.rs. Splice
    # bytes so user content, including an unterminated last line, survives.
    clean_profile() {
        profile=$1
        safe_directory "${profile%/*}" && regular "$profile" || return 0
        size=$(wc -c < "$profile")
        [ "$(tr -d '\000' < "$profile" | wc -c)" -eq "$size" ] || return 0
        range=$(awk -v snippet="$2" -v size="$size" '
            {
                start = end
                end += length($0) + 1
                if (marker && $0 == snippet && end <= size) {
                    # Keep a separator if the user appended more commands.
                    print marker - (blank || end == size), end + 1
                    exit
                }
                marker = ($0 == "# KScript" ? start : 0)
                if (marker) blank = previous == ""
                previous = $0
            }' "$profile")
        [ -n "$range" ] || return 0
        temp=$(mktemp "$profile.XXXXXXXX")
        cp -p "$profile" "$temp"
        if [ "${range% *}" -gt 0 ]; then head -c "${range% *}" "$profile"; fi > "$temp"
        tail -c "+${range#* }" "$profile" >> "$temp"
        mv -f "$temp" "$profile"
        temp=
    }
    if [ "$modify_path" = yes ]; then
        # shellcheck disable=SC2016
        posix='case ":${PATH-}:" in *":$HOME/.kscript/bin:"*) ;; *) export PATH="$HOME/.kscript/bin${PATH:+:$PATH}" ;; esac'
        # shellcheck disable=SC2016
        fish='contains -- "$HOME/.kscript/bin" $PATH; or set -gx PATH "$HOME/.kscript/bin" $PATH'
        for name in .profile .bashrc .bash_login .bash_profile .zshrc .zprofile; do
            clean_profile "$HOME/$name" "$posix"
        done
        if [ -n "${ZDOTDIR:-}" ]; then
            clean_profile "$ZDOTDIR/.zshrc" "$posix"
            clean_profile "$ZDOTDIR/.zprofile" "$posix"
        fi
        clean_profile "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/kscript.fish" "$fish"
    fi
    # Releases kept by `kscript version`: the same files, a folder for each.
    versions=$root/versions
    if [ -d "$versions" ] && [ ! -L "$versions" ]; then
        for kept in "$versions"/*; do
            [ -d "$kept/bin" ] && safe_directory "$kept/bin" && regular "$kept/bin/.kscript-install" ||
                continue
            for file in "$@"; do
                file=$kept/bin/${file##*/}
                if regular "$file"; then rm -f "$file"; fi
            done
            rm -f "$kept/bin/.kscript-install"
            rmdir "$kept/bin" "$kept" 2>/dev/null || :
        done
        # Left by an install or a removal that was stopped: .X.PID.tmp and .gone.
        for left in "$versions"/.*.tmp "$versions"/.*.gone; do
            printf '%s\n' "${left##*/}" |
                grep -Eq '^\.(default|[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?)\.[0-9]+\.(tmp|gone)$' &&
                [ ! -L "$left" ] || continue
            rm -rf "$left"
        done
        if regular "$versions/default"; then rm -f "$versions/default"; fi
        rmdir "$versions" 2>/dev/null || :
    fi
    # The library sets of `kscript update`: libraries/VERSION/N.M. Only the
    # files of a set are removed, and then the folders that are empty.
    libraries=$root/libraries
    if [ -d "$libraries" ] && [ ! -L "$libraries" ]; then
        for set_folder in "$libraries"/*/*/ "$libraries"/.stage/ "$libraries"/.old/; do
            set_folder=${set_folder%/}
            [ -d "$set_folder" ] && safe_directory "$set_folder" || continue
            for name in kscript-libraries-v1.json kscript-ide.vsix kscript-registry-v1.json \
                kscript-registry-v1.sig kscript-rights-v1.json kscript-services; do
                if regular "$set_folder/$name"; then rm -f "$set_folder/$name"; fi
            done
            rmdir "$set_folder" 2>/dev/null || :
        done
        if regular "$libraries/.lock"; then rm -f "$libraries/.lock"; fi
        for release in "$libraries"/*/; do
            release=${release%/}
            [ ! -L "$release" ] || continue
            rmdir "$release" 2>/dev/null || :
        done
        rmdir "$libraries" 2>/dev/null || :
    fi
    rm -f "$@"
    rm "$marker"
    rmdir "$bin" 2>/dev/null || :
    printf 'Removed KScript %s from %s. Open a new terminal to refresh PATH.\n' "$version" "$bin"
    if [ -d "$bin" ]; then
        printf 'Left in %s, not installed by KScript. Move these out before you install here again:\n' "$bin"
        ls -Aq "$bin"
    fi
)
uninstall_kscript "$@"
