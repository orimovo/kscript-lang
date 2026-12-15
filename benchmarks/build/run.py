"""Compare warm toolchain builds and verify every output on the typed workload."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks"))
from peers.run import execute, measure, summary

TYPES = ROOT / "benchmarks/types"
SOURCES = (TYPES / "main.go", TYPES / "main.kscript")
OPTIONS = {"rustc_O": ["-O"], "rustc_1": ["-C", "opt-level=1"], "rustc_0": ["-C", "opt-level=0"]}
FLAGS = ["--edition=2024", "--crate-name", "kscript_app"]
CHECKS = ["-C", "overflow-checks=yes", "-C", "debuginfo=0", "-C", "strip=symbols"]
ENGINES = ("go", "kscript", *OPTIONS)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def rustc(source, option, dest, *, flags=FLAGS):
    command = ["rustc", *flags, *option, *CHECKS, "-", "-o", dest]
    start = time.perf_counter_ns()
    subprocess.run(command, input=source, cwd=ROOT, check=True, timeout=120)
    return time.perf_counter_ns() - start


def write_edit(tmp, edit):
    # Change a real input to prevent hits on identical Go source.
    for path, expr in zip(SOURCES, ("i+1", "i + 1")):
        text = path.read_text(encoding="utf-8")
        if text.count(expr) != 1:
            raise ValueError(f"Unexpected fixture {path.name}")
        (tmp / path.name).write_text(text.replace(expr, expr[:-1] + str(1 + edit)), encoding="utf-8")
    return str(501475000 + 100000 * edit)


def toolchains(cli):
    return {
        "platform": [platform.system(), platform.machine()],
        "python": platform.python_version(),
        "go": execute(["go", "version"])[1].decode().strip(),
        "rustc": execute(["rustc", "--version"])[1].decode().strip(),
        "kscript_sha256": digest(cli),
        "fixtures_sha256": {f.name: digest(f) for f in SOURCES},
    }


def time_processes(folder, order, expected, timings):
    for shift in range(6):
        index = shift % len(order)
        for engine in order[index:] + order[:index]:
            timings[engine].append(measure([folder / engine], engine, expected))


def probe(cli, tmp):
    versions = toolchains(cli)
    metadata = {
        **versions,
        "rustc_flags": FLAGS + CHECKS,
        "rustc_options": OPTIONS,
        "scope": "Warm caches, fresh output paths. One warmup then five matched edits. "
                 "Go and KScript each rebuild the same input immediately. "
                 "emit-rust includes CLI startup and JSON. Direct rustc timings include linking. "
                 "Execution includes process startup, stdout and exit.",
        "rotation": ENGINES,
    }
    builds = {k: [] for k in (*ENGINES, "go_repeat", "kscript_repeat", "emit_rust")}
    timings = {k: [] for k in ENGINES}
    sizes = {k: [] for k in (*ENGINES, "emit_rust")}
    checksums = []
    for edit in range(6):
        expected = write_edit(tmp, edit)
        script = tmp / "main.kscript"
        emitted, payload = execute([cli, "emit-rust", script])
        source = json.loads(payload)["result"]["source"].encode()
        if edit:
            checksums.append(expected)
            builds["emit_rust"].append(emitted)
            sizes["emit_rust"].append(len(source))
        folder = tmp / str(edit)
        folder.mkdir()
        order = ENGINES[edit:] + ENGINES[:edit]
        for engine in order:
            names = [engine] if engine in OPTIONS else [engine, engine + "_repeat"]
            for name in names:
                dest = folder / name
                if engine == "go":
                    elapsed = execute(["go", "build", "-o", dest, tmp / "main.go"])[0]
                elif engine == "kscript":
                    elapsed = execute([cli, "build", script, "--out", dest])[0]
                else:
                    elapsed = rustc(source, OPTIONS[engine], dest)
                if edit:
                    builds[name].append(elapsed)
            for name in names:
                measure([folder / name], name, expected)
            if edit:
                sizes[engine].append((folder / engine).stat().st_size)
        if digest(folder / "kscript") != digest(folder / "rustc_O"):
            raise ValueError("Default KScript and replayed rustc binaries differ")
        if edit:
            time_processes(folder, order, expected, timings)

    if toolchains(cli) != versions:
        raise ValueError("Compiler or input changed during measurement")
    return {"metadata": metadata, "expected_by_edit": checksums, "artifact_bytes": sizes,
            "build": {k: summary(v) for k, v in builds.items()},
            "process": {k: summary(v) for k, v in timings.items()}}


def main(experiment, description):
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ks-build-") as directory:
        print(json.dumps(experiment(args.kscript.resolve(strict=True), Path(directory)), indent=2))


if __name__ == "__main__":
    main(probe, __doc__)
