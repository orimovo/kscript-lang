"""Measure web applications made with `kscript build`, run the way they are deployed.

Instructions and memory are compared with benchmarks/growth/baseline.json and fail the build.
Startup time and request latency depend on the machine, so they are recorded and never fail it.
"""

import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import time

from growth import LIMIT, ROOT, counter, execute, instructions, order

BASELINE = ROOT / "benchmarks/growth/baseline.json"
PERCENT = 10
HOST = "127.0.0.1"
WARM, TIMED, STARTS = 200, 1000, 7
# Requests of each kind in the two counted runs. Their difference leaves startup out.
FEW, MANY = 5, 25
BODIES = (65536, 131072, 262144)
# A server must not keep memory for every request it has answered.
KEPT_KIB = 512
APPS = {
    "starter": {
        "entry": "web.kscript", "flags": ["--read", "data"],
        "requests": {
            "health": ("GET", "/health", b"", b"ok"),
            "page": ("GET", "/", b"", b"<h1>Hello, "),
        }},
    "issues": {
        "entry": "issues.kscript", "flags": [],
        "requests": {
            "html": ("GET", "/issues?state=open", b"", b"3 issues"),
            "template": ("GET", "/issues-template?state=open", b"", b"3 issues"),
            "json": ("GET", "/api/issues?state=open", b"", b'{"count":3,"points":6}'),
        }},
}


def ask(port, method, path, body=b"", expected=b""):
    head = (f"{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {len(body)}\r\n"
            "Content-Type: text/plain\r\nConnection: close\r\n\r\n").encode()
    data = b""
    with socket.create_connection((HOST, port), timeout=30) as connection:
        connection.sendall(head + body)
        while chunk := connection.recv(65536):
            data += chunk
    if not data.startswith(b"HTTP/1.1 200 ") or expected not in data:
        raise ValueError(f"{method} {path}: {data[:300]!r}")


def prepare(cli, scratch, name):
    """The generated starter, with the benchmark's own entry for the second application."""
    folder = scratch / name
    execute([cli, "make", "app", folder.name, "--web"], cwd=scratch)
    entry = APPS[name]["entry"]
    if not (folder / entry).exists():
        shutil.copy(ROOT / "benchmarks/application" / entry, folder)
        execute([cli, "lock", entry], cwd=folder)
    return folder


def commands(cli, folder, name, backends):
    entry = APPS[name]["entry"]
    found = {}
    for backend in backends:
        if backend == "vm":
            found[backend] = [str(cli), "run", entry]
            continue
        out = folder / f"app-{backend}"
        execute([cli, "build", entry, "--out", out, f"--{backend}", "--locked"], cwd=folder)
        found[backend] = [str(out)]
    return found


class Server:
    def __init__(self, command, folder, flags, report=None):
        with socket.socket() as free:
            free.bind((HOST, 0))
            self.port = free.getsockname()[1]
        command = [*command, "--serve", "--listen", f"{HOST}:{self.port}", *flags]
        self.counted = report is not None
        self.start = time.perf_counter_ns()
        self.process = subprocess.Popen(
            counter(command, report) if self.counted else command, cwd=folder,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def __enter__(self):
        deadline = time.monotonic() + 60
        while True:
            try:
                socket.create_connection((HOST, self.port), timeout=30).close()
                return self
            except ConnectionRefusedError:
                if self.process.poll() is not None or time.monotonic() > deadline:
                    self.__exit__()
                    raise ValueError(f"server did not start: {self.process.args}") from None
                time.sleep(0.0005)

    def __exit__(self, *_):
        if self.process.poll() is None:
            pid = self.process.pid
            if self.counted and platform.system() == "Darwin":
                # `time` reports once the program it started has gone.
                pid = int(subprocess.check_output(["pgrep", "-P", str(pid)]))
            os.kill(pid, signal.SIGTERM)
        self.process.wait(timeout=30)

    def memory(self):
        """Resident memory now and at its peak, in KiB. Linux only."""
        status = Path(f"/proc/{self.process.pid}/status")
        if not status.exists():
            return 0, 0
        rows = dict(line.split(":", 1) for line in status.read_text().splitlines() if ":" in line)
        return tuple(int(rows[key].split()[0]) for key in ("VmRSS", "VmHWM"))


def counted(command, folder, flags, requests):
    with tempfile.NamedTemporaryFile(suffix=".count") as report:
        with Server(command, folder, flags, report.name) as server:
            for request in requests:
                ask(server.port, *request)
        return instructions(Path(report.name).read_text(encoding="utf-8", errors="replace"))


def percentile(values, share):
    return sorted(values)[min(len(values) - 1, int(len(values) * share))]


def measure(command, folder, app):
    flags, requests = app["flags"], app["requests"]
    first = next(iter(requests.values()))
    ready = []
    for _ in range(STARTS):
        with Server(command, folder, flags) as server:
            ask(server.port, *first)
            ready.append((time.perf_counter_ns() - server.start) / 1e6)
    timings = {}
    with Server(command, folder, flags) as server:
        for _ in range(WARM):
            for request in requests.values():
                ask(server.port, *request)
        before, _ = server.memory()
        for name, request in requests.items():
            samples = []
            for _ in range(TIMED):
                start = time.perf_counter_ns()
                ask(server.port, *request)
                samples.append((time.perf_counter_ns() - start) / 1000)
            timings[name] = {"p50Us": round(statistics.median(samples), 1),
                             "p95Us": round(percentile(samples, 0.95), 1),
                             "p99Us": round(percentile(samples, 0.99), 1)}
        after, peak = server.memory()
        import re, collections
        pid = server.process.pid
        roll = Path(f"/proc/{pid}/smaps_rollup").read_text().split("\n")[1]
        parts, cur = collections.Counter(), None
        for line in Path(f"/proc/{pid}/smaps").read_text().splitlines():
            if re.match(r"^[0-9a-f]+-", line):
                f = line.split()
                cur = f[1] + " " + (f[5].split("/")[-1] if len(f) > 5 else "anon")
            elif line.startswith("Rss:"):
                parts[cur] += int(line.split()[1])
        print("BREAKDOWN", after, peak, roll, {k: v for k, v in parts.items() if v}, flush=True)
        for _ in range(12):
            with Server(command, folder, flags) as again:
                for _ in range(100):
                    for request in requests.values():
                        ask(again.port, *request)
                now = Path(f"/proc/{again.process.pid}/smaps_rollup").read_text().split("\n")[1]
                print("AGAIN", again.memory(), now, flush=True)
    counts, startup = {}, None
    for name, request in requests.items():
        few, many = (counted(command, folder, flags, [request] * n) for n in (FEW, MANY))
        counts[name] = (many - few) // (MANY - FEW)
        startup = few - FEW * counts[name] if startup is None else startup
    result = {"startupMs": round(statistics.median(ready), 2), "peakKiB": peak,
              "keptKiB": after - before, "latency": timings,
              "startupInstructions": startup, "requestInstructions": counts}
    if "health" in requests:
        result["bodyInstructions"] = [
            counted(command, folder, flags, [("POST", "/echo", b"a" * size, b"a" * size)] * FEW)
            for size in BODIES]
        result["bodyOrder"] = round(order(result["bodyInstructions"]), 2)
    if len(command) == 1:
        result["bytes"] = Path(command[0]).stat().st_size
    return result


def gated(result):
    """The figures one machine cannot change much, by name."""
    return {"startup": result["startupInstructions"], "peakKiB": result["peakKiB"],
            **{f"request {name}": n for name, n in result["requestInstructions"].items()}}


def compare(results, baseline):
    """Rows for the report and the names of figures over their limit."""
    rows, failed = [], []
    for key, result in results.items():
        limits = baseline.get(key)
        if limits is None or limits.keys() != gated(result).keys():
            raise ValueError(f"baseline.json needs every figure of {key}: {gated(result)}")
        for name, value in gated(result).items():
            change = (value / limits[name] - 1) * 100
            over = value * 100 > limits[name] * (100 + PERCENT)
            rows.append((key, name, limits[name], value, change, "FAIL" if over else "pass"))
            if over:
                failed.append(f"{key} {name}")
        if result["keptKiB"] > KEPT_KIB:
            failed.append(f"{key} kept {result['keptKiB']} KiB")
        if result.get("bodyOrder", 0) > LIMIT:
            failed.append(f"{key} body order {result['bodyOrder']}")
    return rows, failed


def table(results, rows):
    lines = ["### Deployed KScript applications", "",
             "| Application | Size | Start | Peak RSS | Kept | Request: p50 / p95 / p99 µs | Body order |",
             "| --- | ---: | ---: | ---: | ---: | --- | ---: |"]
    for key, r in results.items():
        latency = "; ".join(f"{name} {t['p50Us']} / {t['p95Us']} / {t['p99Us']}"
                            for name, t in r["latency"].items())
        size = f"{r['bytes']:,}" if "bytes" in r else "CLI"
        lines.append(f"| {key} | {size} | {r['startupMs']} ms | {r['peakKiB']:,} KiB | "
                     f"{r['keptKiB']} KiB | {latency} | {r.get('bodyOrder', '')} |")
    if rows:
        lines += ["", f"| Application | Figure | Baseline | Now | Change (limit +{PERCENT}%) | Result |",
                  "| --- | --- | ---: | ---: | ---: | --- |"]
        lines += [f"| {key} | {name} | {was:,} | {now:,} | {change:+.1f}% | {result} |"
                  for key, name, was, now, change, result in rows]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, required=True,
                        help="a release build with the host and fast-build features")
    parser.add_argument("--backends", default="fast,native",
                        help="add vm to measure `kscript run` as well")
    parser.add_argument("--json", type=Path)
    parser.add_argument("--record", action="store_true", help="print a new baseline, compare nothing")
    args = parser.parse_args()
    cli = args.kscript.resolve()
    results = {}
    with tempfile.TemporaryDirectory(prefix="kscript-deployed-") as scratch:
        scratch = Path(scratch).resolve()
        for name, app in APPS.items():
            folder = prepare(cli, scratch, name)
            for backend, command in commands(cli, folder, name, args.backends.split(",")).items():
                results[f"{name} {backend}"] = measure(command, folder, app)
    if args.json:
        args.json.write_text(json.dumps(results, indent=1) + "\n")
    rows, failed = [], []
    if not args.record:
        rows, failed = compare(results, json.loads(BASELINE.read_text(encoding="utf-8")))
    text = table(results, rows)
    print(text)
    print(json.dumps({key: gated(result) for key, result in results.items()}, indent=1))
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as file:
            file.write(text)
    if failed:
        raise ValueError("Over the limit: " + ", ".join(failed))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))
