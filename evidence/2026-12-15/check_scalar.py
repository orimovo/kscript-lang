"""Recompute checked arithmetic, text reuse, process timing and peak RSS summaries."""
from statistics import median

from check_competition import checked, read


def pairs(data, case, backend):
    series = data[case][backend]
    before, after = series["before"], series["after"]
    peaks = [series["peak_kib"][k] for k in ("before", "after")]
    for groups, count in [([before, after], 30), (peaks, 10)]:
        for group in groups:
            if len(group) != count or any(type(n) is not int or n <= 0 for n in group):
                raise ValueError(f"Invalid samples for {case} {backend}")
    change = median(100 * (b / a - 1) for a, b in zip(before, after))
    if (change != series["median_change_pct"]
            or series["median_ms"] != [median(v) / 1e6 for v in (before, after)]
            or series["p95_ms"] != [sorted(v)[28] / 1e6 for v in (before, after)]):
        raise ValueError("Inconsistent paired measures")
    print(case, backend, series["median_ms"], f"{change:+.2f}%", "KiB", *map(median, peaks))


def profiles():
    data = read("tool-profiles.json")
    if data["prod"]["app"] != data["dev"]["app"] or "formatter" in data["prod"]:
        raise ValueError("Expected identical applications and a developer-only formatter")
    sizes = {}
    for name in ("prod", "dev"):
        profile = data[name]
        sizes[name] = profile["cli"]["bytes"]
        if name == "dev":
            sizes[name] += profile["formatter"]["bytes"]
        for backend in ("vm", "native"):
            samples = profile["peak_kib"][backend]
            if (len(samples) != 20 or any(type(n) is not int or n <= 0 for n in samples)
                    or median(samples) != profile["median_kib"][backend]):
                raise ValueError(f"Invalid peak RSS for {name} {backend}")
        print(name, sizes[name], "installed bytes, median peak KiB", profile["median_kib"])
    delta = sizes["dev"] - sizes["prod"]
    print("Production savings", delta, "bytes", f"{100 * delta / sizes['dev']:.1f}%")


def main():
    baseline = read("optimized-squares.json")["metadata"]["kscript_sha256"]
    for trial in ["first-text-pairs.json", "scalar-text-pairs.json"]:
        data = read(trial)
        if data["sha256"]["before"] != baseline:
            raise ValueError("Wrong baseline")
        print(trial)
        for case in ("aliases", "types", "imported", "interpolate", "mixed"):
            for backend in ("vm", "native"):
                pairs(data, case, backend)
            print(case, "VM allocation calls and bytes")
            for side in ["before", "after"]:
                heap = data[case]["heap"][side]
                print(side, heap["allocations"] + heap["reallocations"], heap["bytes"])
    squares, types = read("scalar-squares.json"), read("scalar-types.json")
    if any(v["metadata"]["kscript_sha256"] != data["sha256"]["after"] for v in (squares, types)):
        raise ValueError("Peer observations used different KScript builds")
    for name in ("startup", "square_100000", "square_1000000"):
        print(name)
        checked(squares["workloads"][name]["process"], 30)
    checked(types["process"], 30)
    profiles()


if __name__ == "__main__":
    main()
