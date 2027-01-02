"""Check KScript release builds against the Linux x64 budgets."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BUDGETS = ROOT / "benchmarks/budgets.json"
SQUARE = "333328333350000\n"
EXPECTED = {
    "blocks": "4400000\n",
    "text": "350000\n",
    "startup": "6\n",
    "gc": "2500000000\n",
    "types": "501475000\n",
    "aliases": "524288\n",
    "inline": SQUARE,
    "local": SQUARE,
    "imported": SQUARE,
    "shop": "example.com owes GBP67.50\n",
    "interpolate": "<li>99999: User 99999</li>\n",
    "mixed": "9999: @joan Joan@example.com 5m GBP19.50 [1, 2, 3] ✓\n",
}
VM = ("blocks", "inline", "local", "imported", "interpolate", "mixed", "gc", "types", "aliases")
NATIVE = ("blocks", "startup", "imported", "interpolate", "types", "aliases")
RSS = ("types", "aliases")
HEAP = (*VM, "shop", "text")


def fixture(case):
    return {
        "blocks": "examples/bench/blocks/main.kscript",
        "startup": "examples/loop.kscript",
        "shop": "examples/shop/main.kscript",
        "types": "benchmarks/types/main.kscript",
    }.get(case, f"examples/bench/{case}.kscript")


def validate(limits):
    schema = {
        "vm_ms": dict.fromkeys(VM),
        "native_ms": dict.fromkeys(NATIVE),
        "package_ratio": None,
        "native_bytes": None,
        "cli_bytes": None,
        "peak_kib": dict.fromkeys(RSS, {"vm": None, "native": None}),
        "vm_heap": dict.fromkeys(HEAP, {"calls": None, "bytes": None}),
    }

    def check(node, expected, path):
        if expected is None:
            if type(node) not in (float, int) or not math.isfinite(node) or node <= 0:
                raise ValueError(f"{path} requires a finite positive budget")
        elif not isinstance(node, dict) or node.keys() != expected.keys():
            raise ValueError(f"{path} requires exactly {list(expected)}")
        else:
            for key in expected:
                check(node[key], expected[key], f"{path}.{key}")

    check(limits, schema, "budgets")


def execute(command, timeout=30):
    return subprocess.run(command, capture_output=True, cwd=ROOT, timeout=timeout,
                          check=True).stdout


def vm_result(case, result, metered):
    if result["output"] != EXPECTED[case] or result["modules"] != (
            2 if case in ("shop", "imported", "blocks") else 1):
        raise ValueError(f"{case} VM output or module count mismatch")
    samples = result["samplesNs"]
    if (len(samples) != 9 or any(type(v) is not int or v <= 0 for v in samples)
            or statistics.median(samples) != result["medianNs"]):
        raise ValueError(f"{case} invalid VM timings")
    heap = result["heap"]
    if metered:
        if (not isinstance(heap, dict)
                or any(type(heap.get(k)) is not int or heap[k] < 0
                       for k in ("allocations", "reallocations", "bytes"))
                or not heap["allocations"] or not heap["bytes"]):
            raise ValueError(f"{case} invalid VM allocation counters")
    elif heap is not None:
        raise ValueError("Timing requires a build without stats_alloc")
    return result


def vm(cli, case, metered=False):
    data = json.loads(execute([cli, "bench", fixture(case)]))
    return vm_result(case, data["result"], metered)


def native(binary, case):
    samples = []
    for i in range(10):
        start = time.perf_counter_ns()
        output = execute([binary])
        elapsed = time.perf_counter_ns() - start
        if output != EXPECTED[case].encode():
            raise ValueError(f"{case} native output mismatch")
        if i:
            samples.append(elapsed)
    return samples


def peak_kib(binary, case, backend):
    """Measure a single process separately from wall time and allocator events."""
    command = [binary] if backend == "native" else [binary, "run", fixture(case)]
    with tempfile.TemporaryDirectory(prefix="kscript-rss-") as directory:
        report = Path(directory) / "peak"
        output = execute(["/usr/bin/time", "-f", "%M", "-o", report, *command])
        raw = report.read_text(encoding="ascii").strip()
    if not raw.isdecimal() or int(raw) <= 0:
        raise ValueError(f"{case} {backend} invalid peak RSS")
    if backend == "vm":
        output = (json.loads(output)["result"]["output"] + "\n").encode()
    if output != EXPECTED[case].encode():
        raise ValueError(f"{case} {backend} RSS output mismatch")
    return int(raw)


# One endless loop for each kind of work that a built-in counts
# (docs/security.md, "What a step is"). A step stands for about 100 ns.
WEIGHTS = (
    ("text copied, 64 KiB", 'let s = "a"->repeat(65536)', 'let r = s + "b"'),
    *((f"text copied, 1 MiB, round {n}", 'let s = "a"->repeat(1048576)', 'let r = s + "b"')
      for n in (1, 2, 3)),
    ("text copied, 16 MiB", 'let s = "a"->repeat(16777216)', 'let r = s + "b"'),
    ("text walked", 'let s = "a"->repeat(1048576)', 'let r = s->indexOf("b")'),
    ("text searched", 'let s = "a"->repeat(1048576)', 'let r = s->contains("b")'),
    ("text changed", 'let s = "a"->repeat(1048576)', "let r = s->upper()"),
    ("JSON read", "let s = (0..30000)->toJson()", "let r = s->parseJson()"),
    ("items looked at", "let l = 0..30000", "let r = l->contains(-1)"),
    ("items made", 'let s = "a"->repeat(100000)', "let r = s->chars()"),
    ("list converted", "let x: any = (0..30000)->map(fn(i) => i)", "let y: list<float> = x"),
)


def step_times(cli, directory, limits=(5_000_000, 15_000_000)):
    """Report the time of a step for each weight. It fails nothing."""
    rows = ["### Nanoseconds for a charged step", "", "| Work | ns per step |", "| --- | ---: |"]
    for label, setup, work in WEIGHTS:
        source = directory / "step.kscript"
        source.write_text(f"{setup}\nwhile true {{ {work} }}\n", encoding="utf-8", newline="\n")
        times = []
        for limit in limits:
            start = time.perf_counter_ns()
            done = subprocess.run([cli, source, "--steps", str(limit)], capture_output=True,
                                  cwd=directory, timeout=120)
            times.append(time.perf_counter_ns() - start)
            if b"KS_STEP_LIMIT" not in done.stdout + done.stderr:
                raise ValueError(f"{label}: the run did not end for its steps: {done.stderr!r}")
        # The difference of two limits leaves out the start and the setup.
        rows.append(f"| {label} | {(times[1] - times[0]) / (limits[1] - limits[0]):.0f} |")
    summary = "\n".join(rows) + "\n"
    print(summary)
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as file:
            file.write(summary)


def check_time(label, limit, measure):
    """One round on success. Confirm a miss with a majority of three rounds."""
    rounds = []
    for i in range(3):
        value = measure()
        if not math.isfinite(value) or value <= 0:
            raise ValueError(f"{label} invalid timing")
        rounds.append(value)
        if (i == 0 and value <= limit) or (i == 1 and value > limit):
            break
    return rounds, sum(v > limit for v in rounds) >= 2


def check(limits, cli, meter, directory, *, target=None):
    rows = ["### KScript release budgets", "",
            "| Metric | Observations | Ceiling | Result |",
            "| --- | ---: | ---: | --- |"]
    failures = []

    def record(label, values, limit, failed):
        shown = ", ".join(f"{v:.6g}" if isinstance(v, float) else str(v) for v in values)
        rows.append(f"| {label} | {shown} | {limit} | {'FAIL' if failed else 'pass'} |")
        if failed:
            failures.append(label)

    def exact(label, value, limit):
        record(label, [value], limit, value > limit)

    def timing(label, limit, fn):
        values, failed = check_time(label, limit, fn)
        record(label, values, limit, failed)

    exact("production CLI bytes", cli.stat().st_size, limits["cli_bytes"])
    for name in HEAP:
        heap = vm(meter, name, metered=True)["heap"]
        print(name, heap, flush=True)
        budget = limits["vm_heap"][name]
        exact(f"{name} VM allocation calls", heap["allocations"] + heap["reallocations"], budget["calls"])
        exact(f"{name} VM allocated bytes", heap["bytes"], budget["bytes"])

    def sample(name):
        samples = vm(cli, name)["samplesNs"]
        print(name, "VM ns", samples, flush=True)
        return statistics.median(samples) / 1e6

    first = {}
    for name in VM:
        first[name] = sample(name)
        initial = [first[name]]
        timing(f"{name} VM ms", limits["vm_ms"][name],
               lambda: initial.pop() if initial else sample(name))

    ratio = [first["imported"] / first["local"]]
    timing("imported / local VM", limits["package_ratio"],
           lambda: ratio.pop() if ratio else sample("imported") / sample("local"))

    for name in NATIVE:
        binary = directory / name
        flags = ["--target", target] if target else []
        execute([cli, "build", fixture(name), "--out", binary, *flags], timeout=90)
        exact(f"{name} executable bytes", binary.stat().st_size, limits["native_bytes"])

        def sample_process():
            samples = native(binary, name)
            print(name, "native ns", samples, flush=True)
            return statistics.median(samples) / 1e6

        timing(f"{name} native ms", limits["native_ms"][name], sample_process)
        if name in RSS:
            for backend, app in (("vm", cli), ("native", binary)):
                samples = [peak_kib(app, name, backend) for _ in range(3)]
                limit = limits["peak_kib"][name][backend]
                record(f"{name} {backend} peak RSS KiB", samples, limit, max(samples) > limit)

    summary = "\n".join(rows) + "\n"
    print(summary)
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as file:
            file.write(summary)
    if failures:
        raise ValueError("Exceeded performance budgets: " + ", ".join(failures))


def check_production_dependencies(target):
    """Check resolved normal edges. Optional entries in Cargo.lock are expected."""
    command = ["cargo", "tree", "--locked", "--no-default-features", "--edges", "normal",
               "--prefix", "none", "--package", "kscript", "--package", "kscript-image"]
    if target:
        command.extend(["--target", target])
    tree = subprocess.check_output(command, cwd=ROOT, timeout=60, text=True)
    packages = {line.split()[0] for line in tree.splitlines() if line.strip()}
    if not {"kscript", "kscript-image"} <= packages:
        raise ValueError("Incomplete production dependency tree")
    unexpected = packages & {"socket2", "stats_alloc"}
    if unexpected:
        raise ValueError("Optional dependencies in minimal builds: " + ", ".join(sorted(unexpected)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--budgets", type=Path, default=BUDGETS)
    parser.add_argument("--target", choices=["x86_64-unknown-linux-musl"])
    parser.add_argument("--parallel-builds", action="store_true",
                        help="Build the two isolated binaries concurrently before taking any measurements")
    args = parser.parse_args()
    limits = json.loads(args.budgets.read_text(encoding="utf-8"))
    validate(limits)
    check_production_dependencies(args.target)
    build = ["cargo", "build", "--locked", "--release"]
    if args.target:
        build.extend(["--target", args.target])
    build.append("--target-dir")
    target = ROOT / "target"
    # The static command is released profile-guided, so measure it so.
    production = ([sys.executable, "-B", "tools/pgo.py", "--target", args.target, "--target-dir", target]
                  if args.target else [*build, target, "--no-default-features"])
    meter = [*build, target / "meter", "--features", "stats_alloc"]

    def compile_binary(command):
        # tools/pgo.py builds twice.
        subprocess.run(command, cwd=ROOT, check=True, timeout=400 if "tools/pgo.py" in command else 150)

    if args.parallel_builds:
        # Cargo may stage meter beside target/meter before the production
        # build has created target on a cold runner.
        target.mkdir(exist_ok=True)
        # Separate Cargo target directories. Never benchmark during either build.
        with ThreadPoolExecutor(max_workers=1) as pool:
            background = pool.submit(compile_binary, meter)
            compile_binary(production)
            background.result()
    else:
        compile_binary(production)
        compile_binary(meter)
    with tempfile.TemporaryDirectory(prefix="kscript-perf-") as tmp:
        binary = Path(args.target or "") / "release/kscript"
        step_times(target / binary, Path(tmp))
        check(limits, target / binary, target / "meter" / binary, Path(tmp), target=args.target)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as exc:
        sys.exit(f"{exc}\n{exc.stdout!r}\n{exc.stderr!r}")
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        sys.exit(str(exc))
