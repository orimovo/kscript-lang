"""Recompute the 0.1.5 report from its archived samples, offline."""
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "benchmarks" / "build"))
import compare

CANDIDATE = "f541523e3782328c1dc33a9570c7a37624f8bcc8"
RELEASE = "27b7657ed3e95118fc6a7b891d98fa24a83ba6cc"
BASELINE = "046e41aeefe6c8ca94b88e2ebd07ccc934d9d9b498bbd18a666d30f8aa71fed6"
LOCAL = "3d0b6bccb162be084ba00a88671c11b372b543c599445c0c499fe32a1cbad95b"
PUBLISHED = "bd795147027182a5f64397ee66d85d2891eb9be58c9745bb50a53bc104a27c0e"


def require(ok, label):
    if not ok:
        raise ValueError(label)


def load(name):
    return json.loads((HERE / (name + ".json")).read_text(encoding="utf-8"))


def series(name, revision, digest, launches):
    data = load(name)
    meta = data["metadata"]
    require(meta["revision"] == revision and meta["dirty"] is False, name)
    require(meta["runner_sha256"] == sha256(Path(compare.__file__).read_bytes()).hexdigest(),
            "Use the comparison runner from this report's commit")
    require(meta["go"] == "go version go1.27.5 linux/amd64"
            and meta["app_target"] == "x86_64-unknown-linux-musl"
            and meta["profile"] == "fast", "Toolchain")
    for engine, version, expected in (("kscript", "0.1.5", digest), ("baseline", "0.1.4", BASELINE)):
        cli = meta["compilers"][engine]
        require(cli["sha256"] == expected and cli["version"] == "kscript " + version, engine)
    require((meta["builds"], meta["samples"]) == (5, launches), name)
    rows = compare.compare(data["workloads"], 5, launches)
    require(rows == data["comparisons"], "Changed comparisons")
    require([r for r in rows if r["outcome"] == "loss"] == data["losses"], "Changed losses")
    for peer in ("go", "baseline"):
        for stat in ("median", "p95"):
            outcomes = Counter(r["outcome"] for r in rows if r["peer"] == peer and r["stat"] == stat)
            print(name, peer, stat, dict(outcomes))


def memory():
    data = load("memory")
    require(data["compiler_sha256"] == LOCAL and data["go"] == load("candidate")["metadata"]["go"],
            "Compiler RSS toolchain")
    workloads = data["first_build_peak_kib"]
    require(workloads.keys() == compare.agent.ANSWERS.keys(), "Compiler RSS workloads")
    for name, row in workloads.items():
        require(set(row) == set(compare.PAIR), name)
        for samples in row.values():
            require(len(samples) == 5 and all(type(x) is int and x > 0 for x in samples), name)
    for engine in compare.PAIR:
        values = [median(row[engine]) for row in workloads.values()]
        print(engine, "first build peak KiB", min(values), max(values))


if __name__ == "__main__":
    series("candidate", CANDIDATE, LOCAL, 30)
    series("repeat", CANDIDATE, LOCAL, 80)
    series("published", RELEASE, PUBLISHED, 30)
    memory()
