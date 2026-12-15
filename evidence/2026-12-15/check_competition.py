"""Check the source identities, build and execution summaries and paired changes."""
import json
import math
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent


def read(name):
    return json.loads((HERE / name).read_text(encoding="utf-8"))


def checked(group, count):
    for engine, row in group.items():
        raw = row["raw_ns"]
        if len(raw) != count or any(type(n) is not int or n <= 0 for n in raw):
            raise ValueError(f"{engine} requires {count} positive nanosecond samples")
        mid = median(raw) / 1e6
        tail = sorted(raw)[math.ceil(count * .95) - 1] / 1e6
        if (row["median_ms"], row["p95_ms"]) != (mid, tail):
            raise ValueError(f"{engine} inconsistent summary")
        print(f"  {engine}: median {mid:.3f} ms, p95 {tail:.3f} ms")


def main():
    builds = read("build-probe.json")
    changes = read("field-pairs.json")
    squares = read("optimized-squares.json")
    types = read("optimized-types.json")
    if (changes["sha256"]["before"] != builds["metadata"]["kscript_sha256"]
            or changes["sha256"]["after"] != squares["metadata"]["kscript_sha256"]
            or changes["sha256"]["after"] != types["metadata"]["kscript_sha256"]):
        raise ValueError("Mismatched KScript binaries")
    print("Before optimization, warm builds")
    checked(builds["build"], 5)
    checked(builds["process"], 30)
    for engine in ("vm", "native"):
        data = changes["types"][engine]
        before, after = data["before"], data["after"]
        paired = median(100 * (b / a - 1) for a, b in zip(before, after))
        if (len(before) != 30 or len(after) != 30 or data["median_change_pct"] != paired
                or data["median_ms"] != [median(s) / 1e6 for s in (before, after)]
                or data["p95_ms"] != [sorted(s)[28] / 1e6 for s in (before, after)]):
            raise ValueError(f"{engine} inconsistent paired observations")
        print(engine, data["median_ms"], data["p95_ms"], f"paired change {paired:+.1f}%")
    print("VM heap", changes["types"]["heap"])
    for name in ("startup", "square_100000", "square_1000000"):
        print(name)
        checked(squares["workloads"][name]["process"], 30)
    print("Validated types")
    checked(types["process"], 30)


if __name__ == "__main__":
    main()
