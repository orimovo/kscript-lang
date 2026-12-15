#!/bin/sh
# Optional Linux x64 benchmark. Requires rustup's musl target and GNU time.
# Keep the linker experiment and its results out of the release directories.
set -eu
cd "$(dirname "$0")/../.."
test "$(uname -s)-$(uname -m)" = Linux-x86_64
target=x86_64-unknown-linux-musl
out="$PWD/target/musl-thin"
export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
cargo build --locked --release --no-default-features --target "$target" --target-dir "$out" --bin kscript
cargo build --locked --release --features stats_alloc --target "$target" --target-dir "$out/meter" --bin kscript
export KS_BENCH_CLI="$out/$target/release/kscript" KS_BENCH_METER="$out/meter/$target/release/kscript"

# kscript build invokes rustc directly. Scope the target override to this
# subprocess tree and leave all of the backend's normal checks enabled.
KS_BENCH_RUSTC=$(command -v rustc)
export KS_BENCH_RUSTC
wrapper=$(mktemp -d "$out/driver.XXXXXXXX")
trap 'rm -f "$wrapper/rustc"; rmdir "$wrapper"' EXIT
cat > "$wrapper/rustc" <<'DRIVER'
#!/bin/sh
exec "$KS_BENCH_RUSTC" --target=x86_64-unknown-linux-musl "$@"
DRIVER
chmod 700 "$wrapper/rustc"
export PATH="$wrapper:$PATH"
# A timing miss must remain a failure. Preserve both comparison reports
# for diagnosis and propagate the budget result after collecting them.
budget_status=0
python3 -B - <<'PY' || budget_status=$?
import json
import os
from pathlib import Path
import tempfile
from tools import performance

limits = json.loads(performance.BUDGETS.read_text(encoding="utf-8"))
performance.validate(limits)
with tempfile.TemporaryDirectory() as directory:
    performance.check(limits, Path(os.environ["KS_BENCH_CLI"]),
                      Path(os.environ["KS_BENCH_METER"]), Path(directory))
PY
for run in a b; do
    python3 -B benchmarks/agent.py --kscript "$KS_BENCH_CLI" --samples 30 --out "$out/$run"
done
python3 -B benchmarks/footprint.py --kscript "$KS_BENCH_CLI" --samples 30 >"$out/footprint.json"
exit "$budget_status"
