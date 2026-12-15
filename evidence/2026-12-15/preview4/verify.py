"""Recalculate the release comparison from archived measurements, offline."""
from hashlib import sha256
import json
import math
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
REV = "aad6c7d00af6ed37a616110928408bbeadd95200"
TARGET = "x86_64-unknown-linux-musl"
BACKENDS = ("kscript_vm", "kscript_native")


def require(value, message):
    if not value:
        raise ValueError(message)


def samples(raw, count=30):
    require(len(raw) == count and all(type(x) is int and x > 0 for x in raw), "Bad sample")
    return median(raw), sorted(raw)[math.ceil(count * .95) - 1]


def check(series, count=30):
    for name, row in series.items():
        mid, tail = samples(row["raw_ns"], count)
        require(row["verified_samples"] == count and mid / 1e6 == row["median_ms"]
                and tail / 1e6 == row["p95_ms"], name)


def main():
    data = json.loads((HERE / "epyc.json").read_text())
    fp = data["footprint"]
    first, second = data["production"]
    require(len(fp["workloads"]) == 7 and fp["samples"] == 30 and fp["app_target"] == TARGET, "Footprint")
    require(first["fixture_sha256"] == second["fixture_sha256"], "Unmatched fixtures")
    for series in (first, second):
        require(series["revision"] == REV and not series["dirty"] and series["app_target"] == TARGET
                and series["kscript_sha256"] == fp["kscript_sha256"] and series["samples"] == 30
                and series["workloads"].keys() == fp["workloads"].keys(), "Snapshot")
        for name, w in series["workloads"].items():
            require(w["expected"] == fp["workloads"][name]["expected"], name)
            check(w["process"])
        for metric in ("median_ms", "p95_ms"):
            wins = sum(w["process"][k][metric] < w["process"]["go"][metric]
                       for w in series["workloads"].values() for k in BACKENDS)
            print(metric, wins, "/ 14")
            require(wins == 14, metric)
    for name, w in fp["workloads"].items():
        rss, sizes = w["peak_kib"], w["stripped_bytes"]
        for k, row in rss.items():
            require(samples(row["samples"])[0] == row["median"] and max(row["samples"]) == row["max"], k)
        require(all(rss[k]["median"] < rss["go"]["median"] for k in BACKENDS)
                and sizes["kscript_native"] < sizes["go"], name)
        print(name, "KiB", *(rss[k]["median"] for k in (*BACKENDS, "go")), "bytes", sizes)
    for group, key in (("sessions", "kscript_session"), ("probe", "embedded_vm")):
        require(len(data[group]) == 2, group)
        for s in data[group]:
            meta = s["metadata"]
            require(meta["kscript_sha256"] == fp["kscript_sha256"] and meta["go"] == first["versions"]["go"]
                    and meta["rustc"] == first["versions"]["rustc"], group)
            for path, digest in meta["fixtures_sha256"].items():
                require(digest == first["fixture_sha256"]["types"][path], path)
            if group == "sessions":
                expect = [str(501475000 + n * 100000) for n in range(6)] + ["1004150000"]
                require(meta["app_target"] == TARGET and s["expected_by_edit"] == expect, group)
                require(s["structural_ns"][key] > s["structural_ns"]["go"], "Structural cost")
            else:
                runtime = ROOT / "benchmarks/build/image.rs"
                require(sha256(runtime.read_bytes()).hexdigest() == meta["runtime_sha256"]
                        and s["runtime_build_ns"] > 0 and len(s["cases"]) == 6, group)
            check(s["build"], 5)
            check(s["process"])
            print(group, "build medians ms", key, s["build"][key]["median_ms"], "go", s["build"]["go"]["median_ms"])
    require(len(data["budgets"]) == 49, "Missing budgets")
    for row in data["budgets"]:
        label, values, ceiling, verdict = (s.strip() for s in row.strip("|").split("|"))
        values = list(map(float, values.split(",")))
        sample = max(values) if "peak RSS" in label else median(values)
        require(verdict == "pass" and sample <= float(ceiling), label)
    paired = json.loads((HERE / "formatting.json").read_text())
    for tag in ("gnu", "gnu-repeat", "musl"):
        for name in ("interpolate", "mixed"):
            if name not in paired[tag]:
                continue
            for mode in ("vm", "native"):
                row = paired[tag][name][mode]
                print(tag, name, mode, "median and p95 ms", *[
                    tuple(x / 1e6 for x in samples(row[k])) for k in ("before", "after")])
    public = json.loads((HERE / "published.json").read_text())
    release = public["competition"]
    artifact = "046e41aeefe6c8ca94b88e2ebd07ccc934d9d9b498bbd18a666d30f8aa71fed6"
    require(release["revision"] == REV and not release["dirty"] and release["app_target"] == TARGET
            and release["fixture_sha256"] == first["fixture_sha256"]
            and release["kscript_sha256"] == artifact, "Published CLI identity")
    import sys
    sys.path.insert(0, str(ROOT / "benchmarks"))
    import review
    rows = review.compare(release, public["footprint"], public["session"])
    require(len(rows) == 46 and sorted(r["metric"] for r in rows if "request" in r) ==
            sorted(["one-shot build"] * 7 + ["first build", "structural edit"]), "Public gaps")
    for row in rows:
        if "request" not in row:
            require(row["ratio"] < 1, row["metric"])
    for w in release["workloads"].values():
        for key in BACKENDS:
            require(w["process"][key]["median_ms"] < w["process"]["go"]["median_ms"], key)
    print("Verified", REV, "and 49 production budget rows, plus the published Linux x64 CLI")


if __name__ == "__main__":
    main()
