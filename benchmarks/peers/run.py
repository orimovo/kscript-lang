"""Verify and time fresh CLI processes, with builds and preflight outside the samples."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "examples/bench/local.kscript"
ENGINES = ("go", "php", "kscript_vm", "kscript_native")
CASES = {"startup": 0, "square_100000": 100_000, "square_1000000": 1_000_000}

GO = """package main

import "fmt"

func square(x int64) int64 { return x * x }

func main() {
    var total int64
    for i := int64(0); i < COUNT; i++ {
        total += square(i)
    }
    if total != ANSWER {
        panic(total)
    }
    fmt.Println(total)
}
"""

PHP = """<?php
declare(strict_types=1);

function square(int $x): int {
    return $x * $x;
}

$total = 0;
for ($i = 0; $i < COUNT; ++$i) {
    $total += square($i);
}
if ($total !== ANSWER) {
    throw new RuntimeException("Unexpected result");
}
echo $total, PHP_EOL;
"""


def programs(count):
    if count == 0:
        return "0", {
            "go": 'package main\nimport "fmt"\nfunc main() { fmt.Println(0) }\n',
            "php": "<?php echo 0, PHP_EOL;\n",
            "kscript": "echo 0\n",
        }
    expected = str(count * (count - 1) * (2 * count - 1) // 6)
    fixture = FIXTURE.read_text(encoding="utf-8")
    if fixture.count("0..100000 {") != 1 or fixture.count("333328333350000") != 1:
        raise ValueError("Update matched peer workloads for the new local.kscript fixture")
    return expected, {
        "go": GO.replace("COUNT", str(count)).replace("ANSWER", expected),
        "php": PHP.replace("COUNT", str(count)).replace("ANSWER", expected),
        "kscript": fixture.replace("0..100000 {", f"0..{count} {{").replace("333328333350000", expected),
    }


def execute(command):
    start = time.perf_counter_ns()
    process = subprocess.run(command, capture_output=True, timeout=120, cwd=ROOT)
    elapsed = time.perf_counter_ns() - start
    if process.returncode:
        raise RuntimeError(f"{command} exited with {process.returncode}: {process.stdout!r} {process.stderr!r}")
    return elapsed, process.stdout


def measure(command, engine, expected):
    elapsed, out = execute(command)
    if engine == "kscript_vm":
        output = json.loads(out)["result"]["output"]
        valid = output == expected
    else:
        valid = out == (expected + "\n").encode()
    if not valid:
        raise ValueError(f"{command} expected {expected}, received {out!r}")
    return elapsed


def summary(data):
    return {
        "verified_samples": len(data),
        "median_ms": statistics.median(data) / 1e6,
        "p95_ms": sorted(data)[math.ceil(len(data) * 0.95) - 1] / 1e6,
        "min_ms": min(data) / 1e6,
        "max_ms": max(data) / 1e6,
        "raw_ns": data,
    }


def add_target(parser):
    parser.add_argument("--target", choices=["x86_64-unknown-linux-musl"],
                        help="Target for standalone KScript applications")


def target_args(target):
    return ["--target", target] if target else []


def benchmark(directory, cli, samples, fixtures=None, *, php=("php",), target=None, engines=ENGINES):
    def portable_command(command):
        return [str(x).replace(str(directory), "$TMP").replace(str(ROOT), "$ROOT")
                if x != cli else "$KSCRIPT" for x in command]

    if fixtures is None:
        fixtures = {name: programs(count) for name, count in CASES.items()}
    commands, results = {}, {}
    for name, (expected, files) in fixtures.items():
        folder = directory / name
        folder.mkdir()
        for ext, source in files.items():
            (folder / f"main.{ext}").write_text(source, encoding="utf-8")
        go, native = folder / "go-app", folder / "kscript-app"
        script = folder / "main.kscript"
        builds = {
            "go": ["go", "build", "-o", go, folder / "main.go"],
            "kscript_native": [cli, "build", script, "--out", native, *target_args(target)],
        }
        build_ms = {engine: execute(cmd)[0] / 1e6 for engine, cmd in builds.items()}
        commands[name] = {
            "go": [go],
            "php": [*php, folder / "main.php"],
            "kscript_vm": [cli, "run", script],
            "kscript_native": [native],
        }
        results[name] = {
            "expected": expected,
            "build_ms": build_ms,
            "artifact_bytes": {"go": go.stat().st_size, "kscript_native": native.stat().st_size},
            "commands": {k: portable_command(v) for k, v in (builds | {f"run_{e}": commands[name][e] for e in engines}).items()},
        }

    timings = {case: {engine: [] for engine in engines} for case in fixtures}
    # Preflight all peers before collecting a single sample. Rotate the first
    # workload and first engine to avoid always measuring one peer first.
    cases = tuple(fixtures)
    for r in range(-1, samples):
        for i in range(len(cases)):
            # Use the stable case index here. With four cases and four engines
            # the rotating position i would cancel r for each workload.
            case_index = (r + i) % len(cases)
            case = cases[case_index]
            for j in range(len(engines)):
                engine = engines[(r + case_index + j) % len(engines)]
                elapsed = measure(commands[case][engine], engine, results[case]["expected"])
                if r >= 0:
                    timings[case][engine].append(elapsed)
    for name, series in timings.items():
        results[name]["process"] = {engine: summary(raw) for engine, raw in series.items()}
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript")
    parser.add_argument("--samples", type=int, default=30)
    args = parser.parse_args()
    if args.samples < 1:
        parser.error("--samples must be positive")
    cli = args.kscript.resolve(strict=True)
    metadata = {
        "host": platform.platform(),
        "python": platform.python_version(),
        "kscript_sha256": hashlib.sha256(cli.read_bytes()).hexdigest(),
        "fixture_sha256": hashlib.sha256(FIXTURE.read_bytes()).hexdigest(),
        "scope": "Fresh process, warm filesystem cache. Builds and one verified preflight excluded.",
    }
    for cmd in [["go", "version"], ["php", "--version"], ["rustc", "--version"]]:
        metadata[cmd[0]] = execute(cmd)[1].decode().splitlines()[0]
    with tempfile.TemporaryDirectory(prefix="kscript-peers-") as tmp:
        results = benchmark(Path(tmp), cli, args.samples)
    if hashlib.sha256(cli.read_bytes()).hexdigest() != metadata["kscript_sha256"]:
        raise RuntimeError("KScript executable changed during measurement")
    print(json.dumps({"metadata": metadata, "workloads": results}, indent=2))


if __name__ == "__main__":
    main()
