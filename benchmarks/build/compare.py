"""Compare first builds, structural edits and verified standalone apps on Linux.

Use --baseline with the 0.1.4 production CLI. Only the candidate gets --fast.
Warm toolchains, new source directories per first build, normal Go package cache.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import select
from statistics import median
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks"))
import agent
import footprint

peers = agent.peers
PAIR = ("go", "kscript")
ALL = (*PAIR, "baseline")
GO = ["go", "build", "-ldflags=-s -w", "-o"]


def fixture(name, edit=0):
    if name == "types":
        files = {ext: (agent.typed.HERE / f"main.{ext}").read_text(encoding="utf-8")
                 for ext in PAIR}
    else:
        files = {ext: agent.FIXTURES[name][1][ext] for ext in PAIR}
    if edit:
        # Add another conditional on each edit. Even startup must produce a
        # different result, and replacing just the prior operands cannot work.
        value = "0" if name == "startup" else "total"
        for ext, old, declaration, output in (
            ("go", f"fmt.Println({value})", f"result := {value}", "fmt.Println(result)"),
            ("kscript", f"echo {value}", f"var result = {value}", "echo result"),
        ):
            if files[ext].count(old) != 1:
                raise ValueError(f"Unexpected {name} output expression in {ext}")
            branch = "if result >= 0 { result += 1 }\n"
            files[ext] = files[ext].replace(old, declaration + "\n" + branch * edit + output)
    return str(int(agent.ANSWERS[name]) + edit), files


def write(folder, files):
    for ext, source in files.items():
        (folder / f"main.{ext}").write_text(source, encoding="utf-8")


def hashes(files):
    return {key: hashlib.sha256(source.encode()).hexdigest() for key, source in files.items()}


def check_reply(reply, dest, reused=None):
    data = json.loads(reply)
    if (not isinstance(data, dict) or type(data.get("schemaVersion")) is not int
            or data["schemaVersion"] != 1 or "diagnostics" in data
            or not isinstance(data.get("result"), dict)
            or data["result"].get("executable") != str(dest)
            or data["result"].get("reused") is not reused):
        raise ValueError(f"Unexpected build response: {reply!r}")


def build(folder, dest, cli, flags):
    if dest.exists():
        raise ValueError(f"Expected a fresh destination: {dest}")
    if cli is None:
        return peers.execute([*GO, dest, folder / "main.go"])[0]
    elapsed, reply = peers.execute([cli, "build", folder / "main.kscript", "--out", dest, *flags])
    check_reply(reply, dest)
    return elapsed


def request(process, dest, reused):
    process.stdin.write(json.dumps({"out": str(dest)}).encode() + b"\n")
    process.stdin.flush()
    reply = b""
    deadline = time.monotonic() + 120
    while not reply.endswith(b"\n"):
        if not select.select([process.stdout], [], [], max(0, deadline - time.monotonic()))[0]:
            raise TimeoutError("Build session timed out")
        chunk = os.read(process.stdout.fileno(), 65536)
        if not chunk or len(reply) + len(chunk) > 65536:
            raise ValueError(f"Invalid session response: {reply!r}")
        reply += chunk
    end = time.perf_counter_ns()
    check_reply(reply, dest, reused)
    return end


def session(folder, cli, flags, name, builds, offset):
    folder.mkdir()
    first, structural = ({key: [] for key in PAIR} for _ in range(2))
    edited = []
    process = None
    try:
        for edit in range(builds + 1):
            expected, files = fixture(name, edit)
            write(folder, files)
            apps = {key: folder / f"{key}-{edit}" for key in PAIR}
            for key in PAIR[::1 if (edit + offset) % 2 == 0 else -1]:
                dest = apps[key]
                if key == "go":
                    elapsed = build(folder, dest, None, [])
                else:
                    if dest.exists():
                        raise ValueError(f"Expected a fresh destination: {dest}")
                    start = time.perf_counter_ns()
                    if process is None:
                        process = subprocess.Popen(
                            [cli, "build", folder / "main.kscript", "--session", *flags],
                            cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                    elapsed = request(process, dest, edit > int(name == "startup") and "--fast" in flags) - start
                peers.measure([dest], key, expected)
                (structural if edit else first)[key].append(elapsed)
            if edit:
                edited.append((expected, apps))
        extra, _ = process.communicate(timeout=10)
        if process.returncode or extra:
            raise RuntimeError(f"Unexpected session exit {process.returncode}: {extra!r}")
    finally:
        if process is not None and process.poll() is None:
            process.kill()
            process.communicate()
    return first, structural, edited


def executions(variants, samples, rss):
    keys = tuple(variants[0][1])
    times, peaks = ({key: [] for key in keys} for _ in range(2))
    sizes = {key: [apps[key].stat().st_size for _, apps in variants] for key in keys}
    # Keep GNU time out of elapsed observations. Rotate engine order and
    # cycle through every edited pair after its compiler session has exited.
    for memory in (False, True):
        for i in range(samples):
            cycle, variant = divmod(i, len(variants))
            expected, apps = variants[variant]
            # Rotate each edit independently even with an even edit count.
            shift = (cycle + variant) % len(keys)
            commands = {key: [apps[key]] for key in keys[shift:] + keys[:shift]}
            if memory:
                usage = footprint.sample(commands, expected, 1, rss)
                for key in keys:
                    peaks[key].extend(usage[key]["samples"])
            else:
                for key, command in commands.items():
                    times[key].append(peers.measure(command, key, expected))
    return {"process_ns": times, "peak_kib": peaks, "stripped_bytes": sizes}


def workload(folder, name, cli, baseline, builds, samples, fast, target, offset):
    folder.mkdir()
    flags = (["--fast"] if fast else []) + peers.target_args(target)
    expected, files = fixture(name)
    first = {key: [] for key in PAIR}
    apps = {}
    for i in range(builds):
        # Changing only -o can let Go relink an already compiled main.
        source = folder / str(i)
        source.mkdir()
        write(source, files)
        for key in PAIR[::1 if (i + offset) % 2 == 0 else -1]:
            dest = source / key
            elapsed = build(source, dest, cli if key == "kscript" else None, flags)
            peers.measure([dest], key, expected)
            first[key].append(elapsed)
            if i == 0:
                apps[key] = dest
    setup, structural, edited = session(folder / "session", cli, flags, name, builds, offset)
    apps["baseline"] = folder / "baseline"
    old = build(folder / "0", apps["baseline"], baseline, peers.target_args(target))
    peers.measure([apps["baseline"]], "baseline", expected)
    rss = folder / "rss"
    return {
        "expected": expected, "edited_expected": [answer for answer, _ in edited],
        "fixture_sha256": hashes(files),
        "first_ns": first, "session_first_ns": setup, "structural_ns": structural,
        "baseline_build_ns": old,
        **executions([(expected, apps)], samples, rss),
        **{"edited_" + k: v for k, v in executions(edited, samples, rss).items()},
    }


def compare(workloads, builds, samples):
    if (any(type(n) is not int or n < 1 for n in (builds, samples))
            or workloads.keys() != agent.ANSWERS.keys()):
        raise ValueError("Expected positive counts and all seven workloads")
    metrics = {
        "first_ns": (PAIR, builds), "session_first_ns": (PAIR, 1),
        "structural_ns": (PAIR, builds), "process_ns": (ALL, samples),
        "peak_kib": (ALL, samples), "stripped_bytes": (ALL, 1),
        "edited_process_ns": (PAIR, samples), "edited_peak_kib": (PAIR, samples),
        "edited_stripped_bytes": (PAIR, builds),
    }
    rows = []
    for name, expected in agent.ANSWERS.items():
        case = workloads[name]
        if (case.get("expected") != expected or case.get("fixture_sha256") != hashes(fixture(name)[1])
                or type(case.get("baseline_build_ns")) is not int
                or case["baseline_build_ns"] <= 0
                or case.get("edited_expected") != [str(int(expected) + i + 1) for i in range(builds)]):
            raise ValueError(f"Unexpected results for {name}")
        for metric, (engines, count) in metrics.items():
            series = case.get(metric)
            if not isinstance(series, dict) or set(series) != set(engines) or any(
                not isinstance(raw, list) or len(raw) != count
                or any(type(x) is not int or x <= 0 for x in raw)
                for raw in series.values()
            ):
                raise ValueError(f"Missing or invalid {name} {metric} samples")
            for peer in engines:
                if peer == "kscript":
                    continue
                ours, theirs = series["kscript"], series[peer]
                stats = {"median": median}
                if count > 1:
                    stats["p95"] = lambda values: sorted(values)[math.ceil(count * .95) - 1]
                for stat, reduce in stats.items():
                    a, b = reduce(ours), reduce(theirs)
                    rows.append({
                        "workload": name, "metric": metric, "stat": stat, "samples": count,
                        "kscript": a, "peer": peer, "peer_value": b, "ratio": a / b,
                        "outcome": "loss" if a > b else "win" if a < b else "tie",
                        "median_paired_ratio": median(x / y for x, y in zip(ours, theirs)),
                        "slower_rounds": sum(x > y for x, y in zip(ours, theirs)),
                    })
    return rows


def probe(cli, baseline, builds, samples, fast, target):
    def identity():
        return {key: {"sha256": agent.typed.digest(path), "cli_bytes": path.stat().st_size,
                      "version": peers.execute([path, "--version"])[1].decode().strip()}
                for key, path in (("kscript", cli), ("baseline", baseline))}

    compilers = identity()
    if compilers["baseline"]["version"] != "kscript 0.1.4":
        raise ValueError("Expected KScript 0.1.4 as the baseline")
    metadata = {
        "host": platform.platform(), "python": platform.python_version(),
        "cpu": next((line.partition(":")[2].strip()
                     for line in Path("/proc/cpuinfo").read_text().splitlines()
                     if line.startswith("model name")), platform.machine()),
        "runner_sha256": agent.typed.digest(Path(__file__)),
        "go": peers.execute(["go", "version"])[1].decode().strip(),
        "rustc": peers.execute(["rustc", "--version"])[1].decode().strip(),
        "revision": peers.execute(["git", "rev-parse", "HEAD"])[1].decode().strip(),
        "dirty": bool(peers.execute(["git", "status", "--porcelain"])[1]),
        "compilers": compilers, "app_target": target or "host", "go_build": GO,
        "profile": "fast" if fast else "native", "builds": builds, "samples": samples,
        "verified_session_reuse": {"regular": [False] + [fast] * builds,
                                   "startup": [False, False] + [fast] * (builds - 1)},
        "scope": "Warm tools and Go standard library. First includes fresh compiler startup "
                 "and executable publication. One separate session per workload, first request includes startup. "
                 "Each structural edit adds one guarded increment. Unchanged binaries include "
                 "one 0.1.4 build for execution comparisons. Edited executions cycle through "
                 "the changed binaries. All launches verified. Separate GNU time peak RSS pass.",
    }
    with tempfile.TemporaryDirectory(prefix="ks-compare-") as directory:
        root = Path(directory)
        # Populate only standard library dependencies before measuring Go.
        write(root, {"go": 'package main\nimport ("fmt"; "strings")\n'
                           'func main() { fmt.Println(strings.ToUpper("ok")) }\n'})
        build(root, root / "warm", None, [])
        peers.measure([root / "warm"], "go", "OK")
        workloads = {name: workload(root / name, name, cli, baseline, builds, samples, fast, target, i)
                     for i, name in enumerate(agent.ANSWERS)}
    if compilers != identity():
        raise ValueError("Compiler changed during measurements")
    rows = compare(workloads, builds, samples)
    return {"metadata": metadata, "workloads": workloads, "comparisons": rows,
            "losses": [row for row in rows if row["outcome"] == "loss"]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript",
                        help="Candidate release CLI")
    parser.add_argument("--baseline", type=Path, required=True, help="0.1.4 production CLI")
    parser.add_argument("--fast", action="store_true", help="Opt into fast candidate builds")
    parser.add_argument("--builds", type=int, default=5, help="First builds and structural edits per workload (5)")
    parser.add_argument("--samples", type=int, default=30, help="Executions and separate RSS trials per workload (30)")
    peers.add_target(parser)
    args = parser.parse_args()
    if args.samples < 1 or args.builds < 1:
        parser.error("--samples and --builds must be positive")
    print(json.dumps(probe(args.kscript.resolve(strict=True), args.baseline.resolve(strict=True),
                           args.builds, args.samples, args.fast, args.target), indent=2))
