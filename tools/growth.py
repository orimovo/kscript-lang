"""Fail when a KScript operation costs more than its share as its input grows.

The cases run in one application made with `kscript build`, as people deploy it, then in the
`--native` build and in `kscript run`. All three must give the same results. Cost is the number
of instructions the process executes, so a busy shared runner cannot change the outcome:
Cachegrind on Linux, retired instructions on macOS.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "benchmarks/growth"))
import cases  # noqa: E402
import compiling  # noqa: E402

KNOWN = ROOT / "benchmarks/growth/known.json"
# Work that doubles with the input has order 1, and sorting stays under 1.2 at these sizes.
# Work that quadruples has order 2.
LIMIT = 1.35
# A listed case must leave the list once it is clearly in proportion again.
FIXED = 1.2
SIZE = 500
# Growth below this many instructions is noise. macOS also counts the kernel's work.
FLOOR = 5_000_000 if platform.system() == "Darwin" else 20_000
SHOWN = 60
TIMEOUT = 120
NAMES = ("GROWTH_CASE", "GROWTH_SIZE", "GROWTH_SHOW")
BACKENDS = ("fast", "native", "vm")
# `check` is measured apart from the applications.
MEASURED = (*BACKENDS, "check")

INPUT = """export fn name(): string => hostEnv("GROWTH_CASE") ?? ""
export fn size(): int => (hostEnv("GROWTH_SIZE") ?? "0")->toInt()
export fn shown(): bool => hostEnv("GROWTH_SHOW") == "1"
"""


def order(counts, floor=FLOOR):
    """The power of n that the cost follows, from its value at n, 2n and 4n.

    Differences leave out everything the size does not change, such as startup.
    """
    first, second = counts[1] - counts[0], counts[2] - counts[1]
    if second <= 0:
        return 0.0
    if second - 2 * max(first, 0) < floor:
        return min(1.0, math.log2(second / max(first, 1)))
    return math.log2(second / max(first, 1))


def verdict(value, known, exact=platform.system() != "Darwin"):
    if value > LIMIT:
        return "known" if known else "FAIL"
    # Below the noise on macOS says nothing about a listed case.
    if known and value < FIXED and exact:
        return "FIXED"
    return "known" if known else "pass"


def counter(command, report):
    if platform.system() == "Darwin":
        return ["/usr/bin/time", "-l", "-o", str(report), *command]
    return ["valgrind", "--command-line-only=yes", "--tool=cachegrind", "--cache-sim=no",
            "--branch-sim=no", "--cachegrind-out-file=/dev/null", f"--log-file={report}", *command]


def instructions(text):
    found = re.search(r"I\s+refs:\s+([0-9,]+)|([0-9]+)\s+instructions retired", text)
    count = int((found[1] or found[2]).replace(",", "")) if found else 0
    if count <= 0:
        raise ValueError("missing instruction count")
    return count


def execute(command, env=None, cwd=None, status=0):
    result = subprocess.run(command, env={**os.environ, **(env or {})}, cwd=cwd,
                            stdin=subprocess.DEVNULL, capture_output=True, timeout=TIMEOUT)
    if result.returncode != status:
        raise ValueError(f"{command[-1]} {env or ''} exited {result.returncode}: "
                         f"{(result.stderr or result.stdout)[-400:]!r}")
    return result.stdout


def measured(command, directory, env=None, cwd=None, status=0):
    with tempfile.NamedTemporaryFile(dir=directory, suffix=".count") as report:
        execute(counter([str(part) for part in command], report.name), env, cwd, status)
        return instructions(Path(report.name).read_text(encoding="utf-8", errors="replace"))


def project(folder):
    library = folder / "input"
    library.mkdir(parents=True)
    (library / "index.kscript").write_text(INPUT)
    (library / "kscript.json").write_text(json.dumps({
        "schemaVersion": 1, "name": "bench/input", "kind": "library", "version": "1.0.0",
        "exports": {".": "index.kscript"}, "capabilities": [], "dependencies": {}}))
    (folder / "kscript.json").write_text(json.dumps({
        "schemaVersion": 1, "dependencies": {"bench/input": {
            "path": "input", "host": [f"env:{name}" for name in NAMES]}}}))
    (folder / "main.kscript").write_text(cases.source())


def build(cli, folder, backend):
    """The command that runs the application, and how long it took to build."""
    grants = [part for name in NAMES for part in ("--read-env", name)]
    if backend == "vm":
        return [cli, "run", folder / "main.kscript", *grants], None
    start = time.monotonic()
    execute([cli, "build", "main.kscript", "--out", backend, f"--{backend}", "--locked"],
            cwd=folder)
    return [folder / backend, *grants], round(time.monotonic() - start, 1)


def settings(case, size, shown=False):
    return {"GROWTH_CASE": case, "GROWTH_SIZE": str(size), "GROWTH_SHOW": "1" if shown else "0"}


def output(command, backend, case, size):
    text = execute(command, settings(case, size, True)).decode()
    if backend == "vm":
        text = json.loads(text)["result"]["output"] + "\n"
    if text in ("\n", "null\n"):
        raise ValueError(f"{case} has no result on {backend}")
    return text


def load():
    known = json.loads(KNOWN.read_text(encoding="utf-8"))
    every = {**dict.fromkeys(cases.CASES), **dict.fromkeys(compiling.CASES)}
    stray = sorted(set(known) - set(every))
    if stray:
        raise ValueError(f"known.json names cases that do not exist: {stray}")
    for case, entry in known.items():
        if set(entry) != {"why", "order"} or not entry["why"] or not entry["order"] \
                or not set(entry["order"]) <= set(MEASURED):
            raise ValueError(f"known.json needs why and an order per backend: {case}")
    return known


def base_size(case, known):
    size = cases.SIZES.get(case) or compiling.SIZES.get(case)
    # A listed list or map case is slow by definition. Half the size shows it just as well.
    return size or (SIZE // 2 if known and case.startswith(("list.", "map.")) else SIZE)


def selected(names, pattern, half):
    matches = [name for name in names if re.search(pattern, name)]
    return matches if half is None else matches[half::2]


def survey(cli, backends, pattern, jobs, half=None):
    known = load()
    wanted = selected(cases.CASES, pattern, half)
    sources = selected(compiling.CASES, pattern, half)
    with tempfile.TemporaryDirectory(prefix="kscript-growth-") as scratch:
        scratch = Path(scratch).resolve()
        app = scratch / "app"
        project(app)
        if wanted:
            execute([cli, "lock", "main.kscript"], cwd=app)
        # Filled first: the native build takes longest, and the others need not wait for it.
        builds = {}

        def same(case):
            found = {b: output(done.result()[0], b, case, SHOWN) for b, done in builds.items()}
            return case if len(set(found.values())) > 1 else None

        def attempt(job):
            try:
                return grow(*job)
            except subprocess.TimeoutExpired:
                return ValueError(f"{job} ran longer than {TIMEOUT} s")
            except ValueError as error:
                return error

        def grow(backend, case):
            base = base_size(case, backend in known.get(case, {}).get("order", ()))
            sizes = [base, base * 2, base * 4]
            if backend == "check":
                files = [compiling.write(scratch, case, size) for size in sizes]
                counts = [measured([cli, "check", file], scratch) for file in files]
            else:
                command = builds[backend].result()[0]
                counts = [measured(command, scratch, settings(case, size)) for size in sizes]
            return backend, case, sizes, counts, order(counts)

        work = [("check", c) for c in sources] + [(b, c) for b in backends for c in wanted]
        with ThreadPoolExecutor(jobs) as pool:
            for backend in reversed(BACKENDS if wanted else ()):
                builds[backend] = pool.submit(build, cli, app, backend)
            rows = list(pool.map(attempt, work))
            differ = [case for case in pool.map(same, wanted) if case]
            seconds = {b: done.result()[1] for b, done in builds.items() if done.result()[1]}
    broken = [str(row) for row in rows if isinstance(row, ValueError)]
    if broken:
        raise ValueError("\n".join(broken))
    return rows, differ, seconds, known


def report(rows, differ, seconds, known, elapsed):
    results = [(b, c, s, n, o, verdict(o, b in known.get(c, {}).get("order", ())))
               for b, c, s, n, o in rows]
    failed = [r for r in results if r[5] in ("FAIL", "FIXED")]
    listed = [r for r in results if r[5] == "known"]
    lines = ["### KScript growth", "",
             f"{len(results)} measurements in {elapsed:.0f} s, order limit {LIMIT}. "
             + " ".join(f"The {b} application took {s} s to build." for b, s in seconds.items()), "",
             "| Backend | Case | n | Instructions at n, 2n, 4n | Order | Result |",
             "| --- | --- | ---: | ---: | ---: | --- |"]
    for backend, case, sizes, counts, value, result in failed + listed:
        shown = ", ".join(f"{count:,}" for count in counts)
        lines.append(f"| {backend} | {case} | {sizes[0]:,} | {shown} | {value:.2f} | {result} |")
    if differ:
        lines += ["", "Results differ between backends: " + ", ".join(differ)]
    lines += ["", f"{len(results) - len(failed) - len(listed)} measurements pass."]
    return "\n".join(lines) + "\n", failed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, required=True,
                        help="a release build with the host and fast-build features")
    parser.add_argument("--half", type=int, choices=(0, 1), help="measure alternating cases in CI")
    parser.add_argument("--only", default="", help="a pattern of case names")
    parser.add_argument("--backends", default="fast,native",
                        help="what to measure. Results are always compared between all three")
    parser.add_argument("--jobs", type=int, default=os.cpu_count())
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    backends = args.backends.split(",")
    if not set(backends) <= set(BACKENDS):
        raise ValueError(f"backends are {', '.join(BACKENDS)}")
    start = time.monotonic()
    rows, differ, seconds, known = survey(args.kscript.resolve(), backends, args.only, args.jobs, args.half)
    text, failed = report(rows, differ, seconds, known, time.monotonic() - start)
    print(text)
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as file:
            file.write(text)
    if args.json:
        args.json.write_text(json.dumps([dict(zip(
            ("backend", "case", "sizes", "instructions", "order"), row)) for row in rows], indent=1))
    if failed or differ:
        raise ValueError(f"{len(failed)} growth failures, {len(differ)} differing results")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))
