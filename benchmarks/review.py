"""Find remaining Go gaps hidden by the process medians in competition.json."""
import argparse
import json
import math
from pathlib import Path
from statistics import median

import agent


def compare(process, memory, session):
    count = process["samples"]
    agent.compare(process["workloads"], count)  # revalidate every raw timing and expected answer
    if (memory["samples"] != count or memory["workloads"].keys() != process["workloads"].keys()
            or session["metadata"]["go"] != process["versions"]["go"]):
        raise ValueError("Incomplete or incompatible comparisons")
    fixture = process["fixture_sha256"]["types"]
    if any(fixture.get(k) != session["metadata"]["fixtures_sha256"][k] for k in ("main.go", "main.kscript")):
        raise ValueError("Different typed fixtures")
    for other in [memory, session["metadata"]]:
        for key in ["kscript_sha256", "app_target"]:
            if process[key] != other[key]:
                raise ValueError(f"Different {key}")

    rows = []

    def add(workload, metric, mode, ours, go, unit, n, action):
        if not all(type(x) in (int, float) and math.isfinite(x) and x > 0 for x in [ours, go]):
            raise ValueError(f"Invalid {workload} {metric}")
        row = dict(workload=workload, metric=metric, mode=mode, samples=n,
                   kscript=ours, go=go, unit=unit, ratio=ours / go)
        if ours > go:
            row["request"] = action
        rows.append(row)

    for name, w in process["workloads"].items():
        usage = memory["workloads"][name]
        if usage["expected"] != w["expected"]:
            raise ValueError(f"Output mismatch for {name}")
        peaks = {}
        for engine in ("go", "kscript_native", "kscript_vm"):
            peak = usage["peak_kib"][engine]
            raw = peak["samples"]
            if (len(raw) != count or any(type(x) is not int or x <= 0 for x in raw)
                    or median(raw) != peak["median"] or max(raw) != peak["max"]):
                raise ValueError(f"Invalid peak memory for {name} {engine}")
            peaks[engine] = peak["median"]
        for engine in ("kscript_native", "kscript_vm"):
            add(name, "p95", engine, w["process"][engine]["p95_ms"], w["process"]["go"]["p95_ms"],
                "ms", count, agent.ACTIONS[name])
            add(name, "median peak RSS", engine, peaks[engine], peaks["go"], "KiB", count,
                "Separate mapped runtime pages from live heap growth on this workload.")
        sizes = usage["stripped_bytes"]
        add(name, "stripped executable", "kscript_native", sizes["kscript_native"], sizes["go"],
            "bytes", 1, "Inspect linked code and unused runtime routines.")
        builds = w["build_ms"] if name != "types" else {
            k: v["elapsed_ns"] / 1e6 for k, v in w["build"].items()}
        add(name, "one-shot build", "kscript_native", builds["kscript_native"], builds["go"],
            "ms", 1, "Repeat with a warm toolchain and isolate code generation and linking.")

    for key, label in (("first_ns", "first build"), ("structural_ns", "structural edit")):
        pair = session[key]
        add("types", label, "session", pair["kscript_session"] / 1e6, pair["go"] / 1e6,
            "ms", 1, "Profile the full image compilation separately from relinking.")
    for key, label, n in (("build", "operand edits", 5), ("process", "edited process", 30)):
        for engine in ("kscript_session", "go"):
            summary = session[key][engine]
            raw = summary["raw_ns"]
            if (len(raw) != n or any(type(x) is not int or x <= 0 for x in raw)
                    or summary != agent.peers.summary(raw)):
                raise ValueError(f"Invalid session {key}")
        add("types", label, "session", session[key]["kscript_session"]["median_ms"],
            session[key]["go"]["median_ms"], "ms", n, "Inspect relink cost and operand access.")
    return rows


def report(folder):
    def read(name):
        return json.loads((folder / f"{name}.json").read_text(encoding="utf-8"))
    rows = compare(read("competition"), read("footprint"), read("session"))
    gaps = [r for r in rows if "request" in r]
    (folder / "review.json").write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")
    print(f"## Additional Go comparisons · {len(gaps)} gaps across {len(rows)} measurements\n")
    print("Repeat single observations and noisy tail measurements before drawing conclusions. "
          "Close a gap after two matching runs at parity or faster with all checks passing.\n")
    for row in gaps:
        print(f"- [ ] {row['workload']} {row['mode']} {row['metric']} "
              f"(n={row['samples']}) measured {row['kscript']:.3f} {row['unit']} "
              f"against {row['go']:.3f} {row['unit']} for Go. {row['request']}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    report(parser.parse_args().directory)
