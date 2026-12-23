#!/bin/sh
# Emits the issues application four ways. Usage: emit.sh OLD_CLI NEW_CLI TRIAL WORK HERE
set -eu
old=$1 new=$2 trial=$3 work=$4 here=$5
cd "$trial"
emit() { "$1" lock issues.kscript >/dev/null; "$1" emit-rust issues.kscript | python3 -c "import json,sys;print(json.load(sys.stdin)['result']['source'],end='')" >"$work/$2.rs"; }
emit "$old" base; emit "$new" rules
cp kscript-html/src/index.kscript "$work/html-old.kscript"
cp "$here/html-index.kscript" kscript-html/src/index.kscript
emit "$old" html; emit "$new" both
cp "$work/html-old.kscript" kscript-html/src/index.kscript
python3 "$here/cached.py" "$work/both.rs" "$work/cached.rs"
python3 "$here/cached.py" "$work/both.rs" "$work/cached32.rs" large
