"""Rebuild both Rust snapshots under a temporary directory. No tracked outputs."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
BASE = "2ed93b37737a7b21e0f0ca57a49947fa4f78805b"
EXPECTED = "<li>99999: User 99999</li>\n"


def run(directory, *args):
    return subprocess.check_output(args, cwd=directory)


def prepare(tmp):
    archive = tmp / "base.tar"
    run(ROOT, "git", "archive", "--output", str(archive), BASE)
    for name in ("before", "after"):
        directory = tmp / name
        directory.mkdir()
        run(directory, "tar", "-xf", str(archive))
        if name == "after":
            run(directory, "git", "apply", "--whitespace=error", str(HERE / "interpolation.patch"))
        shutil.copyfile(HERE / "interpolate.kscript", directory / "interpolate.kscript")
        run(directory, "cargo", "build", "--release", "--locked", "--offline")
        run(directory, "target/release/kscript", "build", "interpolate.kscript", "--out", "./native")


def measure(directory, index):
    result = json.loads(run(directory, "target/release/kscript", "bench", "interpolate.kscript"))["result"]
    start = time.perf_counter_ns()
    output = run(directory, "./native")
    elapsed = time.perf_counter_ns() - start
    if output != EXPECTED.encode() or result["output"] != EXPECTED:
        raise ValueError(f"output mismatch at pair {index}, {directory.name}")
    return dict(build=directory.name, round=index, native_ns=elapsed,
                vm_ns=result["medianNs"], runs=result["samplesNs"])


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: python3 replay.py NEW_SAMPLES.json")
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        prepare(tmp)
        rows = []
        for index in range(30):
            order = ("before", "after") if index % 2 == 0 else ("after", "before")
            rows.extend(measure(tmp / name, index) for name in order)
    with Path(sys.argv[1]).open("x") as dest:
        json.dump(rows, dest, indent=1)


if __name__ == "__main__":
    main()
