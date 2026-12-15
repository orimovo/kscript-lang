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
OPTIONS = {"rustc_O": ["-O"], "rustc_1": ["-C", "opt-level=1"], "rustc_0": ["-C", "opt-level=0"]}
FLAGS = ["--edition=2024", "--crate-name", "kscript_app"]
CHECKS = ["-C", "overflow-checks=yes", "-C", "debuginfo=0"]
ENGINES = ("go", "kscript", *OPTIONS)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def rustc(source, option, dest):
    command = ["rustc", *FLAGS, *option, *CHECKS, "-", "-o", dest]
    start = time.perf_counter_ns()
    subprocess.run(command, input=source, cwd=ROOT, check=True, timeout=120)
    return time.perf_counter_ns() - start


def probe(cli, tmp):
    sources = [TYPES / "main.go", TYPES / "main.kscript"]
    cli_hash = digest(cli)
    metadata = {
        "platform": [platform.system(), platform.machine()],
        "python": platform.python_version(),
        "go": execute(["go", "version"])[1].decode().strip(),
        "rustc": execute(["rustc", "--version"])[1].decode().strip(),
        "kscript_sha256": cli_hash,
        "fixtures_sha256": {f.name: digest(f) for f in sources},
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
        # Change a real input to prevent hits on identical Go source.
        for path, expr in zip(sources, ("i+1", "i + 1")):
            text = path.read_text(encoding="utf-8")
            if text.count(expr) != 1:
                raise ValueError(f"Unexpected fixture {path.name}")
            (tmp / path.name).write_text(text.replace(expr, expr[:-1] + str(1 + edit)), encoding="utf-8")
        expected = str(501475000 + 100000 * edit)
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
            for shift in range(6):
                for engine in order[shift % len(order):] + order[:shift % len(order)]:
                    timings[engine].append(measure([folder / engine], engine, expected))

    if digest(cli) != cli_hash or any(digest(f) != metadata["fixtures_sha256"][f.name] for f in sources):
        raise ValueError("Compiler or input changed during measurement")
    return {"metadata": metadata, "expected_by_edit": checksums, "artifact_bytes": sizes,
            "build": {k: summary(v) for k, v in builds.items()},
            "process": {k: summary(v) for k, v in timings.items()}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ks-build-") as directory:
        print(json.dumps(probe(args.kscript.resolve(strict=True), Path(directory)), indent=2))
