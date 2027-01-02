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
repository=orimovo/kscript-lang
umask 077
d=$(mktemp -d "$root/.kscript-update.XXXXXXXX")
trap 'rm -rf "$d"' EXIT
trap 'exit 1' HUP INT TERM
cd "$d"
# curl says nothing itself: what it says can repeat a proxy with its password.
lost() {
    case $1 in
        5) why="the proxy cannot be found or read" ;;
        6) why="the name was not found" ;;
        7) why="no connection" ;;
        22) why="the file is not published or was refused" ;;
        28) why="it took too long" ;;
        35) why="no secure connection" ;;
        60) why="the certificate is not trusted" ;;
        *) why="the download broke off" ;;
    esac
    fail "Cannot download $2: $why (curl error $1)"
}
get() {
    curl -q -fsL --proto '=https' --proto-redir '=https' --max-time 120 --max-filesize "$2" -o "$1" "$3" || lost "$?" "${3##*/}"
    [ "$(wc -c < "$1")" -le "$2" ] || fail "Oversized $1"
}
# Without a release, install.sh is printed for the command to read.
if [ -z "$6" ]; then
    get pin 65536 "https://raw.githubusercontent.com/$repository/main/install.sh"
    cat pin
    exit 0
fi
version=$6
printf '%s\n' "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?' ||
    fail "Invalid version"
base=https://github.com/$repository/releases/download/v$version
get SHA256SUMS 65536 "$base/SHA256SUMS"
hash=$(awk -v name="$asset" '$2==name {n++; h=$1; fields=NF} END {
    if(n!=1 || fields!=2 || length(h)!=64 || h~/[^0-9a-f]/) exit 1
    print h
}' SHA256SUMS) || fail "Invalid SHA256SUMS"
get setup 33554432 "$base/$asset"
if [ "$3" = macos ]; then digest=$(shasum -a 256 setup); else digest=$(sha256sum setup); fi
[ "${digest%% *}" = "$hash" ] || fail "SHA-256 mismatch"
chmod 700 setup
./setup --root "$root" --no-modify-path --upgrade-from "$2" "$version" "$5" ${7:+"$7"} >/dev/null
