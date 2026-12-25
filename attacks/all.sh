#!/bin/bash
# all.sh NAME..: the same attacks on a server of each compiler, one beside the other. Only for this branch.
set -e
H=$(cd "$(dirname "$0")" && pwd); W=$PWD
(cd "$H/atk" && go build -o ../atk-linux .)
for n in "$@"; do
  export KSCRIPT_CATALOG=$W/$n/kscript-libraries-v1.json KSCRIPT_HOME=$W/$n/config
  mkdir -p "$H/apps"; cd "$H/apps"; "$W/$n/kscript" make app "$n" --web > /dev/null
  cp "$H/app.kscript" "$n"; cd "$n"; "$W/$n/kscript" lock app.kscript > /dev/null; "$W/$n/kscript" build app.kscript --out built --locked > /dev/null
done
cd "$H"
run() { for n in "$@"; do python3 -B attack.py "$W/$n/kscript" "$n" $CASES; done; }
CASES="gsplit gload gburst gflood gmemory"; run "$@"; run "$@"
CASES="slow half smuggle cut idle reader"; run "$1" "${@: -1}"
