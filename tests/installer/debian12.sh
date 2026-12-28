#!/usr/bin/env bash
# Install and use both Linux profiles on Debian 12, with no compiler, network or root.
# usage: bash tests/installer/debian12.sh DIST
set -euo pipefail

if [ "${1:-}" != --inside ]; then
    image=debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
    here=$(cd "$(dirname "$0")" && pwd)
    dist=$(cd "$1" && pwd)
    limit=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["cli_bytes"])' "$here/../../benchmarks/budgets.json")
    exec docker run --rm --network none --user 1000:1000 --workdir /tmp --env HOME=/tmp --env LIMIT="$limit" \
        --volume "$here/debian12.sh:/check.sh:ro" --volume "$dist:/dist:ro" "$image" bash /check.sh --inside
fi

same() { [ "$1" = "$2" ] || { echo "Expected $2, got $1" >&2; exit 1; }; }
needs() {
    newest=$(grep -aoE 'GLIBC_2\.[0-9]+' "$1" | sort -Vu | tail -n 1 || true)
    echo "$1: ${newest:-static}"
    [ "$(printf '%s\n' GLIBC_2.36 $newest | sort -V | tail -n 1)" = GLIBC_2.36 ] || { echo "$1 needs a newer glibc than Debian 12" >&2; exit 1; }
}

echo 'echo 21+21' > hello.kscript
for profile in prod dev; do
    setup=$(echo /dist/kscript-setup-linux-*-$profile)
    needs "$setup"
    "$setup" --root "/tmp/$profile" --no-modify-path
    needs "/tmp/$profile/bin/kscript"
    same "$("/tmp/$profile/bin/kscript" hello.kscript)" 42
done

# The shipped file, which the performance job does not build.
size=$(stat -c %s /tmp/prod/bin/kscript)
echo "Production CLI: $size of $LIMIT bytes"
[ "$size" -le "$LIMIT" ]
# On x64 production is static, so it runs on any Linux.
if [ "$(uname -m)" = x86_64 ]; then
    for file in /dist/kscript-setup-linux-x64-prod /tmp/prod/bin/kscript; do
        if grep -aq 'ld-linux\|GLIBC_2' "$file"; then echo "$file is not static" >&2; exit 1; fi
    done
fi

# A full disk is an output error in both shipped profiles. The panic hook
# must report KS_IO and exit cleanly even when a backtrace is requested.
for profile in prod dev; do
    for trace in 0 1 full; do
        code=0
        RUST_BACKTRACE=$trace "/tmp/$profile/bin/kscript" context > /dev/full 2> said || code=$?
        same "$code" 3
        if ! grep -Fq 'error[KS_IO]' said || grep -Fq 'KS_CRASH' said; then
            cat said >&2
            exit 1
        fi
    done
done

cli=/tmp/dev/bin/kscript
needs /tmp/dev/bin/kscript-fmt
needs /tmp/dev/bin/kscript-css
case $("$cli" fmt hello.kscript --env dev) in *'echo 21 + 21'*) ;; *) echo 'The formatter did not run' >&2; exit 1 ;; esac
"$cli" build hello.kscript --out hello
needs hello
same "$(./hello)" 42
if [ "$(uname -m)" = x86_64 ]; then
    "$cli" build hello.kscript --out hello-static --target x86_64-unknown-linux-musl
    needs hello-static
    same "$(./hello-static)" 42
fi

# A web application uses another prebuilt runtime.
"$cli" make app site --fullstack --database none
cd site
"$cli" build main.kscript --out ../server --locked
cd ..
needs server
./server --listen 127.0.0.1:18099 --serve &
server=$!
trap 'kill "$server"' EXIT
for _ in $(seq 50); do
    if exec 3<> /dev/tcp/127.0.0.1/18099; then break; fi 2> /dev/null
    sleep 0.1
done
printf 'GET / HTTP/1.1\r\nHost: 127.0.0.1:18099\r\nConnection: close\r\n\r\n' >&3
IFS= read -r status <&3
same "${status%$'\r'}" 'HTTP/1.1 200 OK'
echo 'Debian 12 runs both profiles and the applications they build'
