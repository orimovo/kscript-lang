"""Compare one native build session with Go's ordinary warm package cache."""
import json
import subprocess
import time

import argparse
from pathlib import Path
import tempfile

from run import ROOT, execute, measure, summary, toolchains, write_edit
from peers.run import add_target, target_args


def probe(cli, tmp, target=None):
    versions = toolchains(cli)
    kinds = ("go", "kscript_session")
    builds = {k: [] for k in kinds}
    timings = {k: [] for k in kinds}
    first, changed, expected = {}, {}, []
    # Include starting KScript in the first observation. Use the same output
    # convention, work directory and fresh destinations as the ordinary probe.
    for edit in range(7):
        answer = write_edit(tmp, edit)
        if edit == 6:
            # A real instruction change forces the cached image to be replaced.
            for ext, old, new in (("go", "fmt.Println(total)", "fmt.Println(total * 2)"),
                                  ("kscript", "echo total", "echo total * 2")):
                path = tmp / ("main." + ext)
                src = path.read_text(encoding="utf-8")
                if src.count(old) != 1:
                    raise ValueError("Expected one output expression")
                path.write_text(src.replace(old, new), encoding="utf-8")
            answer = str(int(answer) * 2)
        expected.append(answer)
        folder = tmp / str(edit)
        folder.mkdir()
        order = kinds if edit % 2 == 0 else kinds[::-1]
        for name in order:
            dest = folder / name
            if name == "go":
                elapsed = execute(["go", "build", "-o", dest, tmp / "main.go"])[0]
            else:
                payload = json.dumps({"out": str(dest)}).encode() + b"\n"
                start = time.perf_counter_ns()
                if edit == 0:
                    process = subprocess.Popen([cli, "build", tmp / "main.kscript", "--session",
                                                *target_args(target)],
                                               cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                process.stdin.write(payload)
                process.stdin.flush()
                reply = process.stdout.readline()
                elapsed = time.perf_counter_ns() - start
                if json.loads(reply).get("result") != {"executable": str(dest), "reused": 0 < edit < 6}:
                    raise RuntimeError(repr(reply))
            if edit == 0:
                first[name] = elapsed
            elif edit == 6:
                changed[name] = elapsed
            else:
                builds[name].append(elapsed)
            measure([dest], name, answer)
        if 0 < edit < 6:
            for r in range(6):
                for name in (order if r % 2 == 0 else order[::-1]):
                    timings[name].append(measure([folder / name], name, answer))
    process.stdin.close()
    if process.wait(timeout=10) or process.stdout.read() or versions != toolchains(cli):
        raise RuntimeError("Session failed or compiler or inputs changed")
    return {"metadata": {**versions, "app_target": target or "host", "scope": "Warm toolchains, one persistent KScript compiler, "
                          "ordinary Go build process per edit. First includes session startup. "
                          "Five integer changes then a structural change. All outputs verified."},
            "first_ns": first, "structural_ns": changed, "expected_by_edit": expected,
            "build": {k: summary(v) for k, v in builds.items()},
            "process": {k: summary(v) for k, v in timings.items()}}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript")
    add_target(parser)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="ks-session-") as tmp:
        print(json.dumps(probe(args.kscript.resolve(strict=True), Path(tmp), args.target), indent=2))
