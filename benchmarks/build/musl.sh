#!/bin/sh
# Reproduce the Linux x64 production configuration. Requires rustup's
# musl target, GNU time and the same peer tools as benchmarks/agent.py.
set -eu
cd "$(dirname "$0")/../.."
test "$(uname -s)-$(uname -m)" = Linux-x86_64
target=x86_64-unknown-linux-musl
cli="$PWD/target/$target/release/kscript"
out="$PWD/target/musl-thin"
mkdir -p "$out"
# Keep reports available to diagnose a timing miss, then propagate failure.
budget_status=0
python3 -B tools/performance.py --target "$target" || budget_status=$?
for run in a b; do
    python3 -B benchmarks/agent.py --kscript "$cli" --target "$target" --samples 30 --out "$out/$run"
done
python3 -B benchmarks/footprint.py --kscript "$cli" --target "$target" --samples 30 >"$out/footprint.json"
for run in a b; do
    python3 -B benchmarks/build/session.py --kscript "$cli" --target "$target" >"$out/session-$run.json"
done
exit "$budget_status"
