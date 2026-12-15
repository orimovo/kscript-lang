"""Compare two KScript release binaries on alternating, checked workloads."""

import argparse
import hashlib
import json
from pathlib import Path
import statistics
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from performance import EXPECTED, execute, fixture, peak_kib, vm


def compare(compilers, case, tmp, rss=False):
    programs = {}
    for name, cli in compilers.items():
        programs[name] = tmp / f"{case}-{name}"
        execute([cli, "build", fixture(case), "--out", programs[name]], timeout=90)
    results = {key: {name: [] for name in compilers} for key in ("vm", "native")}
    for pair in range(30):
        for name in (list(compilers) if pair % 2 == 0 else reversed(compilers)):
            data = json.loads(execute([compilers[name], "bench", fixture(case)]))["result"]
            if data.get("heap") is not None:
                raise ValueError("Use an uninstrumented release build")
            start = time.perf_counter_ns()
            output = execute([programs[name]])
            elapsed = time.perf_counter_ns() - start
            if data["output"] != EXPECTED[case] or output != EXPECTED[case].encode():
                raise ValueError(f"{case} output mismatch at pair {pair}")
            results["vm"][name].append(data["medianNs"])
            results["native"][name].append(elapsed)
    for samples in results.values():
        before, after = samples["before"], samples["after"]
        samples["median_ms"] = [statistics.median(s) / 1e6 for s in (before, after)]
        samples["p95_ms"] = [sorted(s)[28] / 1e6 for s in (before, after)]
        samples["median_change_pct"] = statistics.median(
            100 * (b / a - 1) for a, b in zip(before, after))
    if rss:
        for backend, binaries in (("vm", compilers), ("native", programs)):
            peaks = {name: [] for name in binaries}
            for pair in range(10):
                for name in (list(binaries) if pair % 2 == 0 else reversed(binaries)):
                    peaks[name].append(peak_kib(binaries[name], case, backend))
            results[backend]["peak_kib"] = peaks
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--meters", nargs=2, type=Path, metavar=("BEFORE_METER", "AFTER_METER"))
    parser.add_argument("--case", choices=("interpolate", "mixed", "types", "aliases", "imported"), action="append")
    parser.add_argument("--rss", action="store_true", help="Sample peak KiB separately with GNU time")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        compilers = {}
        for name, path in (("before", args.before), ("after", args.after)):
            cli = Path(directory) / name
            cli.write_bytes(path.read_bytes())
            cli.chmod(0o700)
            compilers[name] = cli
        report = {"sha256": {k: hashlib.sha256(p.read_bytes()).hexdigest()
                             for k, p in compilers.items()}}
        for case in args.case or ("interpolate", "mixed"):
            report[case] = compare(compilers, case, Path(directory), args.rss)
            if args.meters:
                report[case]["heap"] = {
                    name: vm(cli.resolve(), case, metered=True)["heap"]
                    for name, cli in zip(compilers, args.meters)
                }
        print(json.dumps(report, indent=2))
