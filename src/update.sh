export PATH=/usr/bin:/bin LC_ALL=C
fail() { echo "$*" >&2; exit 1; }
root=${1%/bin/kscript}
marker=$root/bin/.kscript-install
if [ -z "$root" ] || [ "$root" = "$1" ] || [ -L "$root/bin" ] || [ -L "$1" ] ||
   [ ! -f "$marker" ] || [ -L "$marker" ] ||
   ! printf '%s\n' "$2" | cmp -s - "$marker"; then
    fail "Expected a managed KScript installation."
fi
asset=kscript-setup-$3-$4-$5
umask 077
d=$(mktemp -d "$root/.kscript-update.XXXXXXXX")
trap 'rm -rf "$d"' EXIT
trap 'exit 1' HUP INT TERM
cd "$d"
get() {
    curl -q -fsSL --proto '=https' --proto-redir '=https' --max-time 120 --max-filesize "$2" -o "$1" "$3"
    [ "$(wc -c < "$1")" -le "$2" ] || fail "Oversized $1"
}
get pin 65536 https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.sh
version=$(awk -F= -v old="$2" '/^ *version=/ {v=$2; n++; fields=NF} END {
    if(n!=1 || fields!=2 || v!~/^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$/) exit 1
    split(old,a,/[.-]/)
    split(v,b,/[.-]/)
    if(!a[4]) a[4]="stable"
    if(!b[4]) b[4]="stable"
    for(i=1; i<=5; i++) if(a[i]!=b[i]) break
    if (a[i] < b[i]) print v
    else print old
}' pin) || fail "Invalid version"
done_update() {
    if [ "$6" = json ]; then
        printf '{"schemaVersion":1,"result":{"version":"%s"}}\n' "$version"
    else
        echo "KScript $version is current"
        if [ "$version" != "$2" ] && [ "$5" = dev ]; then
            echo "In a project, move its libraries up: kscript lib update"
        fi
    fi
    exit 0
}
if [ "$version" = "$2" ]; then done_update "$@"; fi
base=https://github.com/orimovo/kscript-lang/releases/download/v$version
get SHA256SUMS 65536 "$base/SHA256SUMS"
hash=$(awk -v name="$asset" '$2==name {n++; h=$1; fields=NF} END {
    if(n!=1 || fields!=2 || length(h)!=64 || h~/[^0-9a-f]/) exit 1
    print h
}' SHA256SUMS) || fail "Invalid SHA256SUMS"
get setup 33554432 "$base/$asset"
if [ "$3" = macos ]; then digest=$(shasum -a 256 setup); else digest=$(sha256sum setup); fi
[ "${digest%% *}" = "$hash" ] || fail "SHA-256 mismatch"
chmod 700 setup
./setup --root "$root" --no-modify-path --upgrade-from "$2" "$version" "$5" >/dev/null
done_update "$@"
