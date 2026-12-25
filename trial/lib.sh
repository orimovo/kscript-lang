# shellcheck shell=sh
# Helpers of try.sh. POSIX sh.
FAILED=0
LANG_RAW=https://raw.githubusercontent.com/orimovo/kscript-lang
LIB_RELEASES=https://github.com/orimovo/kscript-libraries/releases/download

step() { # NAME COMMAND...
    name=$1
    shift
    if out=$("$@" 2>&1); then
        echo "PASS  $name"
    else
        status=$?
        echo "FAIL  $name (exit $status)"
        printf '%s\n' "$out" | tail -n 8 | sed 's/^/      /'
        FAILED=$((FAILED + 1))
        return 1
    fi
}

skip() { echo "SKIP  $1"; }
note() { echo "NOTE  $1"; }

fetch() { curl -fsSL --proto '=https' --proto-redir '=https' --max-time 300 "$@"; }

install_from() { # REF ROOT [installer options]: the public installer at main or at a tag
    ref=$1
    root=$2
    shift 2
    fetch "$LANG_RAW/$ref/install.sh" -o "$T/install-$ref.sh" &&
        sh "$T/install-$ref.sh" --root "$root" --no-modify-path "$@"
}

is_version() { # ROOT VERSION
    got=$("$1/bin/kscript" --version) || return 1
    echo "$got"
    [ "$got" = "kscript $2" ]
}

flip() { # FILE: change the middle byte
    at=$(($(wc -c < "$1") / 2))
    old=$(dd if="$1" bs=1 skip="$at" count=1 2>/dev/null | od -An -tu1 | tr -d ' ')
    printf "\\$(printf '%03o' $(((old + 1) % 256)))" |
        dd of="$1" bs=1 seek="$at" conv=notrunc 2>/dev/null
}

libraries_tag() { KSCRIPT_ENV=dev "$1/kscript" --verify-libraries; } # BINDIR

signed_accepted() { # BINDIR EXPECTED_TAG. An unsigned build prints no tag.
    tag=$(libraries_tag "$1") || return 1
    echo "verified tag: '$tag'"
    [ -n "$tag" ] && { [ -z "$2" ] || [ "$tag" = "$2" ]; }
}

changed_refused() { # BINDIR FILE: one changed byte in a copy must be refused
    copy=$(mktemp -d "$T/tamper.XXXXXX") || return 1
    cp -R "$1/." "$copy/" || return 1
    libraries_tag "$copy" >/dev/null 2>&1 || { echo "the unchanged copy fails"; return 1; }
    flip "$copy/$2"
    if cmp -s "$1/$2" "$copy/$2"; then echo "no byte changed"; return 1; fi
    if said=$(libraries_tag "$copy" 2>&1); then
        echo "accepted a changed $2"
        return 1
    fi
    echo "$said"
    case $said in *KS_CATALOG_SIGNATURE*) rm -rf "$copy" ;; *) return 1 ;; esac
}

check_signed() { # BINDIR EXPECTED_TAG
    step "the signed catalogue is accepted" signed_accepted "$1" "$2"
    for file in kscript-libraries-v1.json kscript-registry-v1.json kscript-registry-v1.sig; do
        step "one changed byte in $file is refused" changed_refused "$1" "$file"
    done
}
