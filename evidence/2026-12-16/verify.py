"""Recalculate the KScript build comparisons and validate each HTTP response count."""
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "benchmarks/build"))
import compare
sys.path.insert(0, str(ROOT / "benchmarks/http"))
from load import summary

REVISION = "7860ba394f4ebdc10a39a88648538184e8a56596"
PUBLISHED = "bd795147027182a5f64397ee66d85d2891eb9be58c9745bb50a53bc104a27c0e"
HTTP_CLI = "28f4925f33f9f3d963e127a7b1732df8158a0c4923b41ce87017b72888e50cd8"
HTTP_ASSETS = {
    "kscript-libraries-v1.json": "09e77a2dc3650ec22d5d7e82e22fb06fc69ee299e07216c9ecb0f15aff0a1cab",
    "app/kscript-http/src/index.kscript": "202c089435648ec8d4cacd62af0a167ef4333bb6cb15bdc3f87c2bec885e44f1",
    "app/kscript.lock": "e856cc3aecdb1b312aaf76a668ec55012ff7a9ede89ed9f510b991711ef60b9b",
    "health-native": "a901ddfcb16cff0b17e4cd8a721a8b24f33ff3bb18ef407ab4ad2614a33ac49e",
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def load_file(name):
    return json.loads((HERE / name).read_text(encoding="utf-8"))


def builds(name):
    report = load_file(name)
    meta = report["metadata"]
    require(meta["revision"] == REVISION and meta["dirty"] is False, "Runner snapshot")
    require(meta["runner_sha256"] == sha256(Path(compare.__file__).read_bytes()).hexdigest(),
            "Run the archived version of compare.py")
    require(meta["builds"] == 5 and meta["samples"] == 30 and meta["profile"] == "fast", "Probe size")
    rows = compare.compare(report["workloads"], 5, 30)
    require(rows == report["comparisons"], "Inconsistent comparisons")
    require([r for r in rows if r["outcome"] == "loss"] == report["losses"], "Missing loss")
    print(name, Counter((r["stat"], r["outcome"]) for r in rows if r["peer"] == "go"))
    return meta["compilers"]["kscript"]["sha256"]


def http(name, digest, workers, cpu=None):
    report = load_file(name)
    meta = report["meta"]
    require(meta["artifacts"]["kscript"]["sha256"] == digest, "CLI mismatch")
    if cpu:
        print(name, meta["startUTC"])
        require(cpu in meta["cpu"] and (meta["warmup"], meta["rounds"], meta["perBatch"]) == (250, 4, 512),
                "Machine or workload mismatch")
        require(meta["request"] == "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                "Request mismatch")
        for path, expected in HTTP_ASSETS.items():
            require(meta["artifacts"][path]["sha256"] == expected, f"Mismatched {path}")
        for path in ("app/health.kscript", "health.go", "health.php"):
            require(sha256((ROOT / "benchmarks/http" / Path(path).name).read_bytes()).hexdigest()
                    == meta["artifacts"][path]["sha256"], "HTTP implementation mismatch")
    for tool in ("bench.py", "load.py", "client.go"):
        require(sha256((ROOT / "benchmarks/http" / tool).read_bytes()).hexdigest()
                == meta["artifacts"][tool]["sha256"], "HTTP probe mismatch")
    for engine in ("VM", "standalone"):
        command = meta["commands"][engine]
        actual = int(command[command.index("--workers") + 1]) if "--workers" in command else 1
        require(actual == workers, "Worker count")
    for clients in ("1", "8"):
        runs = report["runs"][clients]
        require(len(runs) == 4, "Missing trial")
        for engine in ("VM", "standalone", "Go", "PHP"):
            for run in runs:
                batches = run[engine]["samples"]
                require([b["round"] for b in batches] == list(range(meta["rounds"])), "Rounds")
                for batch in batches:
                    require(not batch["errors"] and batch["wallNs"] > 0
                            and len(batch["latencyNs"]) == meta["perBatch"]
                            and all(n > 0 for n in batch["latencyNs"]), "Failed batch")
            row = summary(runs, engine)
            require(row == report["results"][clients][engine] and row["verified"] == 8192, "HTTP summary")
            print(workers, clients, engine, row["rps"], row["medianUs"], row["p95Us"], row["rssMedianKiB"])


if __name__ == "__main__":
    digest = builds("results.json")
    require(builds("reference.json") == PUBLISHED, "Expected published 0.1.5 archive")
    for workers in (1, 4):
        http(f"load-{workers}.json", digest, workers)
        http(f"http/i9-load-{workers}.json", HTTP_CLI, workers, "i9-11950H")
    for trial in ("a", "b"):
        http(f"http/epyc-load-1-{trial}.json", HTTP_CLI, 1, "EPYC 9354")
    pairs = load_file("pairs.json")
    require(pairs["compilers"] == {"candidate": digest, "reference": PUBLISHED}, "Compiler pair")
    require(pairs["workloads"].keys() == compare.agent.ANSWERS.keys(), "Paired workload set")
    from statistics import median
    for name, case in pairs["workloads"].items():
        expected, files = compare.fixture(name)
        require(case["expected"] == expected and case["fixture_sha256"] == compare.hashes(files), name)
        row = []
        for metric, count in [("first_ns", 20), ("process_ns", 100), ("peak_kib", 100), ("stripped_bytes", 1)]:
            current, prior = [case[metric][key] for key in ("candidate", "reference")]
            require(len(current) == len(prior) == count and all(type(n) is int and n > 0 for n in current + prior), metric)
            row.append(round(median(current) / median(prior), 3))
        print(name, row)
