"""Recompute the release formatter and peer results from raw nanoseconds."""
import json
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent


def stats(samples):
    if len(samples) != 30 or any(type(n) is not int or n <= 0 for n in samples):
        raise ValueError("Expected 30 positive nanosecond samples")
    return median(samples) / 1e6, sorted(samples)[28] / 1e6


def main():
    formatter = json.loads((HERE / "formatter-pairs.json").read_text())
    peers = json.loads((HERE / "release-peers.json").read_text())
    if peers["metadata"]["kscript_sha256"] != formatter["sha256"]["after"]:
        raise ValueError("Different compiler binaries")
    for case in ("interpolate", "mixed"):
        for engine in ("vm", "native"):
            result = formatter[case][engine]
            a, b = result["before"], result["after"]
            medians, tails = zip(stats(a), stats(b))
            change = median((y / x - 1) * 100 for x, y in zip(a, b))
            if (list(medians) != result["median_ms"] or list(tails) != result["p95_ms"]
                    or result["median_change_pct"] != change):
                raise ValueError(f"{case} {engine} inconsistent summary")
            print(case, engine, "median ms", medians, "p95 ms", tails,
                  f"paired change {change:+.1f}%")
        for label in ("before", "after"):
            heap = formatter[case]["heap"][label]
            print(label, "allocation calls", heap["allocations"] + heap["reallocations"],
                  "bytes", heap["bytes"])
    types = json.loads((HERE / "refinement-peers.json").read_text())
    for engine in ("go", "php", "kscript_vm", "kscript_native",
                   "kscript_vm_repeat", "kscript_native_repeat"):
        row = types["process"][engine]
        mid, tail = stats(row["raw_ns"])
        if (mid, tail) != (row["median_ms"], row["p95_ms"]):
            raise ValueError(f"types {engine} inconsistent summary")
        print("types", engine, f"median {mid:.3f} ms, p95 {tail:.3f} ms")
        if engine in ("kscript_vm", "kscript_native"):
            repeated = types["process"][engine + "_repeat"]["raw_ns"]
            change = median(100 * (x / y - 1) for x, y in zip(row["raw_ns"], repeated))
            if types["median_paired_reuse_change_pct"][engine] != change:
                raise ValueError(f"types {engine} inconsistent paired change")
            print(engine, f"paired reuse change {change:+.1f}%")
    for engine, build in types["build"].items():
        print("types", engine, "build ms", build["elapsed_ns"] / 1e6)
    for case in ("startup", "square_100000", "square_1000000"):
        for engine in ("go", "php", "kscript_vm", "kscript_native"):
            row = peers["workloads"][case]["process"][engine]
            mid, tail = stats(row["raw_ns"])
            if (mid, tail) != (row["median_ms"], row["p95_ms"]):
                raise ValueError(f"{case} {engine} inconsistent summary")
            print(case, engine, f"median {mid:.3f} ms, p95 {tail:.3f} ms")


if __name__ == "__main__":
    main()
