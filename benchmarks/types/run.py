"""Measure checked typed reuse in fresh processes, with separate build timings."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import statistics
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "benchmarks"))
from peers.run import target_args, execute, measure, summary

NAMES = ("kim", "joan_01", "my.team-7", "abcdefghijklmnopqrst")
ANSWER = str(sum(i + 1 + len(NAMES[i % 4]) + j for i in range(10000) for j in range(10)))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def repeated(script):
    # Change only where the two typed assignments are performed.
    bindings = "    let company: CompanyId = rawId\n    let user: Username = raw\n"
    loop = "    for j in 0..10 {\n"
    if script.count(bindings + loop) != 1:
        raise ValueError("Update the repeated conversion control for this fixture")
    nested = "".join("    " + line for line in bindings.splitlines(True))
    return script.replace(bindings + loop, loop + nested)


def verify_bindings(cli, source, inside):
    # Count static instruction sites, not executions or allocations.
    data = json.loads(execute([cli, "bytecode", source])[1])["result"]
    ops = data["bodies"][0]["instructions"]
    checks = [i for i, op in enumerate(ops) if op["op"].startswith("Refine(")]
    loops = [i for i, op in enumerate(ops) if op["op"].startswith("RangeEnd(")]
    if (len(loops) != 2 or len(checks) != 2 or
            not all(i > loops[0] and (i > loops[1]) == inside for i in checks)):
        raise ValueError(f"Unexpected placement of refinement checks in {source.name}")


def benchmark(tmp, cli, samples, *, php=("php",), target=None):
    script = HERE / "main.kscript"
    control = tmp / "repeated.kscript"
    control.write_text(repeated(script.read_text(encoding="utf-8")), encoding="utf-8")
    fixtures = [script, control, HERE / "main.go", HERE / "main.php"]
    metadata = {
        "platform": [platform.system(), platform.machine()],
        "python": platform.python_version(),
        "kscript_sha256": digest(cli),
        "fixture_sha256": {f.name: digest(f) for f in fixtures},
        "scope": "Warm filesystem, one verified preflight, then rotating fresh processes. "
                 "Native and Go executables prebuilt. VM includes loading, compilation and JSON. "
                 "PHP CLI includes parsing. Build times are single observations using existing caches.",
        "records": 10000, "uses_per_record": 10, "expected_output": ANSWER,
    }
    for version in [["go", "version"], ["rustc", "--version"], [*php, "--version"]]:
        metadata[version[0]] = execute(version)[1].decode().splitlines()[0]

    builds, runs = {}, {"php": [*php, HERE / "main.php"]}
    for engine, source in [("go", HERE / "main.go"), ("kscript_native", script),
                           ("kscript_native_repeat", control)]:
        app = tmp / engine
        if engine == "go":
            command = ["go", "build", "-o", app, source]
        else:
            verify_bindings(cli, source, source == control)
            command = [cli, "build", source, "--out", app, *target_args(target)]
            runs[engine.replace("native", "vm")] = [cli, "run", source]
        builds[engine] = {"elapsed_ns": execute(command)[0], "artifact_bytes": app.stat().st_size}
        runs[engine] = [app]

    # The peer runner decodes KScript VM JSON and verifies exact stdout elsewhere.
    timings = {engine: [] for engine in runs}
    engines = list(runs)
    metadata["process_order"] = engines
    for round_id in range(-1, samples):
        start = round_id % len(engines)
        for engine in engines[start:] + engines[:start]:
            elapsed = measure(runs[engine], engine.removesuffix("_repeat"), ANSWER)
            if round_id >= 0:
                timings[engine].append(elapsed)

    if digest(cli) != metadata["kscript_sha256"] or any(
            digest(f) != metadata["fixture_sha256"][f.name] for f in fixtures):
        raise ValueError("A fixture or executable changed during the benchmark")
    return {"metadata": metadata, "build": builds,
            "process": {engine: summary(raw) for engine, raw in timings.items()},
            "median_paired_reuse_change_pct": {
                key: statistics.median(100 * (a / b - 1) for a, b in
                                       zip(timings[key], timings[key + "_repeat"]))
                for key in ["kscript_vm", "kscript_native"]}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript")
    parser.add_argument("--samples", type=int, default=30)
    options = parser.parse_args()
    if options.samples < 1:
        parser.error("--samples must be positive")
    with tempfile.TemporaryDirectory(prefix="kscript-types-") as directory:
        report = benchmark(Path(directory), options.kscript.resolve(strict=True), options.samples)
    print(json.dumps(report, indent=2))
