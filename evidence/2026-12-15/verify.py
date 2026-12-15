"""Recalculate the suggestion tables using Python's standard library only."""
import csv
import json
import math
from pathlib import Path
from statistics import median
import sys

HERE = Path(__file__).resolve().parent


def load(file):
    return json.loads((HERE / file).read_text())


def require(condition, message):
    if not condition:
        raise ValueError(message)


def delta(before, after):
    return 100 * median(y / x - 1 for x, y in zip(before, after, strict=True))


def rust(path):
    samples = json.loads(path.read_text())
    expected = [(i, b) for i in range(30) for b in
                (("before", "after") if i % 2 == 0 else ("after", "before"))]
    require([(r["round"], r["build"]) for r in samples] == expected, "pair order")
    for row in samples:
        require(len(row["runs"]) == 9 and min(row["runs"]) > 0, "invalid VM samples")
        require(median(row["runs"]) == row["vm_ns"] and row["native_ns"] > 0, "bad timing")
    for key in ("vm_ns", "native_ns"):
        a, b = [[r[key] for r in samples if r["build"] == name] for name in ("before", "after")]
        wins = sum(y < x for x, y in zip(a, b))
        print(key, "median ms", *(round(median(v) / 1e6, 2) for v in (a, b)),
              "p95 ms", *(round(sorted(v)[28] / 1e6, 2) for v in (a, b)),
              f"paired change {delta(a, b):+.1f}%, {wins}/30 faster")


def web():
    with (HERE / "http.csv").open(newline="") as f:
        rows = list(csv.DictReader(f))
    by_key = {}
    for r in rows:
        key = (r["suite"], int(r["cpus"]), r["path"], r["name"], int(r["round"]))
        require(key not in by_key, f"duplicate {key}")
        require(int(r["errors"]) == int(r["warmup_errors"]) == 0, f"load errors {key}")
        for metric in ("requests", "rps", "p50_ms", "p99_ms", "cpu_us", "pss"):
            value = float(r[metric])
            require(math.isfinite(value) and value > 0, f"invalid {metric} in {key}")
        by_key[key] = r

    def values(suite, cpus, route, name, metric="rps"):
        return [float(by_key[suite, cpus, route, name, i][metric]) for i in range(4)]

    runs = load("runs.json")["runs"]
    for run in runs:
        suite, cpus = run["suite"], run["cpus"]
        print(suite, cpus, "CPUs, notes", run["notes_before"], "to", run["notes_after"])
        for name in run["contracts"]:
            require(run["proof"][name + "/api/many"] == [30, 30], "sequential SQL count")
            require(run["proof"][name + "/api/many-set"] == [3, 30], "set SQL count")
        if suite == "field":
            continue
        routes = {k[2] for k in by_key if k[:2] == (suite, cpus)}
        require(len(routes) == {"improved": 3, "drivers": 4, "final": 7}[suite], "missing route")
        for route in sorted(routes):
            rates = {name: median(values(suite, cpus, route, name)) for name in run["contracts"]}
            if suite == "drivers" and route == "/api/many":
                print("  ten reads", {k: round(rates[k]) for k in ["goks", "no_cache", "gopq"]})
            if suite == "improved":
                for metric in ("rps", "cpu_us", "p99_ms"):
                    a, b = [values(suite, cpus, route, name, metric) for name in ("goks", "gofast")]
                    print(" ", route, metric, f"{delta(a, b):+.1f}%")
            if suite == "final":
                print(" ", route, "top three", sorted(rates, key=rates.get, reverse=True)[:3],
                      "generated Go", round(rates["gofinal"]))
        if suite == "final":
            require(run["notes_before"] == run["notes_after"] == 0, "final row leak")
            require(len(run["writes"]) == len(run["contracts"]) * 4, "missing CRUD checks")
            require(all(a == b == 0 for _, _, a, b in run["writes"]), "CRUD row leak")

    changes = {}
    for name, a, b, change in load("disconnects.json"):
        require(b - a == change, "inconsistent disconnect counts")
        changes[name] = change
    require(changes["gofinal"] == 0, "revised disconnect test")
    require(sorted(load("writes.json").values()) == [64] * 5, "incomplete SQL sequence")
    print("disconnect row deltas", changes)
    print(len(rows), "timed HTTP samples checked")


if __name__ == "__main__":
    rust(Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "samples.json")
    web()
