"""Requests a second of several KScript compilers and Go in one job. Only for this branch.

python3 -B measure.py NAME=COMMIT ...   beside bench.py and client.go, with NAME/kscript and
NAME/kscript-libraries-v1.json for each compiler.
"""
import json
import os
from contextlib import ExitStack
from pathlib import Path
import shutil
import socket
from statistics import median
import subprocess as sp
import sys
import time

import bench
from bench import COMMANDS, rotate, server

ROOT = Path(__file__).resolve().parent
MEMORY = "--memory" in sys.argv
NAMES = [a.split("=")[0] for a in sys.argv[1:] if "=" in a]
COUNT, ROUNDS = 512, 4


def tool(name):
    return dict(os.environ, KSCRIPT_CATALOG=str(ROOT / name / "kscript-libraries-v1.json"),
                KSCRIPT_HOME=str(ROOT / name / "config"), KSCRIPT_ENV="prod")


def run(name, *args, cwd):
    sp.run([ROOT / name / "kscript", *map(str, args)], cwd=cwd, env=tool(name), check=True, stdout=sp.DEVNULL)


def threads(pid):
    """Processor time in ns and voluntary switches of each thread, by its name."""
    found = {}
    for task in Path(f"/proc/{pid}/task").iterdir():
        try:
            name = (task / "comm").read_text().strip()
            ns = int((task / "schedstat").read_text().split()[0])
            switches = int((task / "status").read_text().split("\nvoluntary_ctxt_switches:")[1].split()[0])
        except (FileNotFoundError, ProcessLookupError):
            continue
        old = found.get(name, (0, 0))
        found[name] = (old[0] + ns, old[1] + switches)
    return found


def prepare():
    sp.run(["go", "build", "-o", "health-go", "health.go"], check=True)
    sp.run(["go", "build", "-o", "client", "client.go"], check=True)
    COMMANDS.clear()
    COMMANDS["Go"] = ["./health-go", "{}"]
    for name in NAMES:
        shutil.rmtree(f"{name}/app", ignore_errors=True)
        Path(name, "built").unlink(missing_ok=True)
        run(name, "make", "app", "app", "--web", cwd=name)
        shutil.copy("health.kscript", f"{name}/app")
        run(name, "lock", "health.kscript", cwd=f"{name}/app")
        run(name, "build", "health.kscript", "--out", ROOT / name / "built", "--locked", cwd=f"{name}/app")
        COMMANDS[f"{name} app"] = [f"{name}/built", "--serve", "--listen", "{}"]
        # `env` becomes the program, so the process is still the server.
        COMMANDS[f"{name} run"] = ["env", *(f"{k}={tool(name)[k]}" for k in ("KSCRIPT_CATALOG", "KSCRIPT_HOME")),
                                   f"{name}/kscript", "run", f"{name}/app/health.kscript", "--serve", "--listen", "{}", "--locked"]


def quantile(values, share):
    values = sorted(values)
    return values[min(len(values) - 1, int(len(values) * share))]


def compare(workers, clients, trials):
    plain = {k: list(v) for k, v in COMMANDS.items()}
    if workers > 1:
        for k, cmd in COMMANDS.items():
            if k != "Go":
                at = cmd.index("--serve") + 1
                cmd[at:at] = ["--workers", str(workers)]
    rps, latency, cost = ({k: [] for k in COMMANDS} for _ in range(3))
    for trial in range(trials):
        order = rotate(list(COMMANDS), trial)
        info = {k: {} for k in order}
        with ExitStack() as stack:
            servers = {k: stack.enter_context(server(k, info[k])) for k in order}
            before = {k: threads(info[k]["pid"]) for k in order}
            walls = dict.fromkeys(order, 0)
            for r in range(ROUNDS):
                for k in rotate(order, r):
                    sample = json.loads(sp.check_output(["./client", "%s:%d" % servers[k], str(clients), str(COUNT)], timeout=60))
                    if sample["errors"] or len(sample["latencyNs"]) != COUNT:
                        raise SystemExit(f"WRONG {k}: {sample['errors'][:2]}")
                    walls[k] += sample["wallNs"]
                    latency[k] += sample["latencyNs"]
            for k in order:
                n = COUNT * ROUNDS
                rps[k].append(n * 1e9 / walls[k])
                after = threads(info[k]["pid"])
                cost[k].append({t: ((after[t][0] - before[k].get(t, (0, 0))[0]) / n / 1000,
                                    (after[t][1] - before[k].get(t, (0, 0))[1]) / n) for t in after})
    COMMANDS.clear()
    COMMANDS.update(plain)
    print(f"\n== workers {workers}, clients {clients}, {trials} trials of {COUNT * ROUNDS} requests")
    print(f"{'server':<14}{'median':>8}{'low 25%':>9}{'top 25%':>9}{'to Go':>9}{'25%':>8}{'75%':>8}{'p50 us':>8}{'p95 us':>8}{'p99 us':>8}  trials above Go")
    for k, values in rps.items():
        shares = [(a / b - 1) * 100 for a, b in zip(values, rps["Go"])]
        print(f"{k:<14}{median(values):8.0f}{quantile(values, .25):9.0f}{quantile(values, .75):9.0f}"
              f"{median(shares):+8.1f}%{quantile(shares, .25):+7.1f}%{quantile(shares, .75):+7.1f}%"
              + "".join(f"{quantile(latency[k], p) / 1000:8.0f}" for p in (.5, .95, .99))
              + f"  {sum(s > 0 for s in shares)} of {len(shares)}")
    for k, trials_ in cost.items():
        names = sorted({t for c in trials_ for t in c})
        parts = []
        for t in names:
            us = median(c.get(t, (0, 0))[0] for c in trials_)
            sw = median(c.get(t, (0, 0))[1] for c in trials_)
            if us > .05:
                parts.append((us, f"{t} {us:.1f} us {sw:.2f} sleeps"))
        print(f"cost of a request, {k}: total {sum(us for us, _ in parts):.1f} us; " + ", ".join(p for _, p in sorted(parts, reverse=True)[:6]))
    sys.stdout.flush()


def memory():
    print("| Compiler | Program | Workers | Peak KiB | Peak without files KiB |\n| --- | --- | ---: | ---: | ---: |")
    for name in NAMES:
        run(name, "make", "app", "starter", "--web", cwd=name)
        folder = ROOT / name / "starter"
        for kind in ("fast", "native"):
            run(name, "build", "web.kscript", "--out", folder / f"app-{kind}", f"--{kind}", "--locked", cwd=folder)
            for workers in (1, 4, 8):
                peaks = []
                for _ in range(7):
                    with socket.socket() as s:
                        s.bind(("127.0.0.1", 0))
                        addr = s.getsockname()
                    cmd = [str(folder / f"app-{kind}"), "--serve", "--listen", "%s:%d" % addr, "--workers", str(workers), "--read", "data"]
                    with sp.Popen(cmd, cwd=folder, stdout=sp.DEVNULL, stderr=sp.DEVNULL) as proc:
                        try:
                            until = time.monotonic() + 10
                            while True:
                                try:
                                    ask(addr)
                                    break
                                except ConnectionRefusedError:
                                    if time.monotonic() > until:
                                        raise
                                    time.sleep(.005)
                            for _ in range(400):
                                ask(addr)
                            rows = dict(l.split(":", 1) for l in Path(f"/proc/{proc.pid}/status").read_text().splitlines())
                            hwm, files = (int(rows[k].split()[0]) for k in ("VmHWM", "RssFile"))
                            peaks.append((hwm, hwm - files))
                        finally:
                            proc.kill()
                print(f"| {name} | {kind} | {workers} | {median(p[0] for p in peaks)} | {median(p[1] for p in peaks)} |", flush=True)


CALLS = {0: "read", 1: "write", 3: "close", 7: "poll", 16: "ioctl", 24: "yield", 44: "sendto", 45: "recvfrom", 48: "shutdown",
         54: "setsockopt", 72: "fcntl", 202: "futex", 230: "clock_nanosleep", 232: "epoll_wait", 233: "epoll_ctl", 281: "epoll_pwait", 288: "accept4"}


def calls():
    """x86-64 only: the numbers of the calls. The kernel counts, so the server hardly notices."""
    count = 4096
    for clients in (1, 8):
        for name in COMMANDS:
            info = {}
            with server(name, info) as addr:
                script = ("tracepoint:raw_syscalls:sys_enter /pid == %d/ { @c[comm, args.id] = count(); } "
                          "tracepoint:raw_syscalls:sys_exit /pid == %d && args.id == 45 && args.ret == -11/ { @c[comm, 1000] = count(); } "
                          "BEGIN { printf(\"go\\n\"); }") % (info["pid"], info["pid"])
                with sp.Popen(["sudo", "bpftrace", "-f", "json", "-e", script], stdout=sp.PIPE, stderr=sp.STDOUT, text=True) as trace:
                    while '"go' not in (line := trace.stdout.readline()):
                        if not line:
                            raise SystemExit("bpftrace did not start")
                    sp.run(["./client", "%s:%d" % addr, str(clients), str(count)], stdout=sp.DEVNULL, check=True)
                    sp.run(["sudo", "pkill", "-INT", "bpftrace"], check=True)
                    lines = trace.stdout.read().splitlines()
            found = {}
            for line in lines:
                if line.startswith("{") and "@c" in line:
                    for key, n in json.loads(line)["data"]["@c"].items():
                        comm, number = key.rsplit(",", 1)
                        found.setdefault(comm, {})[CALLS.get(int(number), "empty recvfrom" if number == "1000" else number)] = n / count
            for comm, rows in sorted(found.items()):
                shown = ", ".join(f"{k} {v:.2f}" for k, v in sorted(rows.items(), key=lambda r: -r[1]) if v >= .02)
                if shown:
                    print(f"CALLS clients {clients} {name:<10} {comm}: {shown}", flush=True)


def spent():
    """The time inside each system call, waits included. Tracing makes all of it slower."""
    count = 4096
    for name in COMMANDS:
        info = {}
        with server(name, info) as addr:
            script = ("tracepoint:raw_syscalls:sys_enter /pid == %d/ { @s[tid] = nsecs; @n[tid] = args.id; } "
                      "tracepoint:raw_syscalls:sys_exit /pid == %d && @s[tid]/ { @t[comm, @n[tid]] = sum(nsecs - @s[tid]); delete(@s[tid]); } "
                      "BEGIN { printf(\"go\\n\"); } END { clear(@s); clear(@n); }") % (info["pid"], info["pid"])
            with sp.Popen(["sudo", "bpftrace", "-f", "json", "-e", script], stdout=sp.PIPE, stderr=sp.STDOUT, text=True) as trace:
                while '"go' not in (line := trace.stdout.readline()):
                    if not line:
                        raise SystemExit("bpftrace did not start")
                before = threads(info["pid"])
                sp.run(["./client", "%s:%d" % addr, "8", str(count)], stdout=sp.DEVNULL, check=True)
                after = threads(info["pid"])
                sp.run(["sudo", "pkill", "-INT", "bpftrace"], check=True)
                lines = trace.stdout.read().splitlines()
        found = {}
        for line in lines:
            if line.startswith("{") and '"@t"' in line:
                for key, n in json.loads(line)["data"]["@t"].items():
                    comm, number = key.rsplit(",", 1)
                    found.setdefault(comm, {})[CALLS.get(int(number), number)] = n / count / 1000
        for comm, rows in sorted(found.items()):
            cpu = (after.get(comm, (0, 0))[0] - before.get(comm, (0, 0))[0]) / count / 1000
            shown = ", ".join(f"{k} {v:.1f}" for k, v in sorted(rows.items(), key=lambda r: -r[1]) if v >= .05)
            print(f"CALLS us {name:<10} {comm} (cpu {cpu:.1f}): {shown}", flush=True)


def ask(addr):
    with socket.create_connection(addr, timeout=10) as s:
        s.sendall(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        data = b""
        while part := s.recv(65536):
            data += part
    if not data.startswith(b"HTTP/1.1 200 "):
        raise SystemExit(data[:200])


if __name__ == "__main__":
    if MEMORY:
        memory()
    elif "--time" in sys.argv:
        prepare()
        spent()
    elif "--calls" in sys.argv:
        prepare()
        calls()
    else:
        print(next((l for l in Path("/proc/cpuinfo").read_text().splitlines() if l.startswith("model name")), os.uname().machine), os.cpu_count(), "processors")
        prepare()
        compare(1, 8, 24)
        compare(1, 1, 8)
        compare(4, 8, 8)
