"""Paired VM comparison of two production CLIs built with different profiles.

Build each CLI with its own --target-dir (for example
`cargo build --locked --release --no-default-features --config 'profile.release.panic="abort"'`),
then run: python3 -B benchmarks/build/opt_compare.py BASE CANDIDATE [ROUNDS].
Runs alternate order each round. Prints candidate/base ratios of median `kscript bench` times."""
import json
from pathlib import Path
import statistics
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
CASES = {"blocks": "examples/bench/blocks/main.kscript", "types": "benchmarks/types/main.kscript"}
NAMES = ("blocks", "inline", "local", "imported", "interpolate", "mixed", "gc", "types", "aliases")


def median_ms(cli, case):
    path = CASES.get(case, f"examples/bench/{case}.kscript")
    out = subprocess.run([cli, "bench", path], cwd=ROOT, capture_output=True, check=True, timeout=60).stdout
    return json.loads(out)["result"]["medianNs"] / 1e6


def main():
    base, candidate = sys.argv[1:3]
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 21
    ratios = {}
    for case in NAMES:
        samples = {base: [], candidate: []}
        for i in range(rounds):
            for cli in ((base, candidate) if i % 2 == 0 else (candidate, base)):
                samples[cli].append(median_ms(cli, case))
        ratios[case] = statistics.median(samples[candidate]) / statistics.median(samples[base])
        print(f"{case:12} {ratios[case]:.3f}")
    print(f"geomean {statistics.geometric_mean(ratios.values()):.3f}  worst {max(ratios.values()):.3f}")


if __name__ == "__main__":
    main()
