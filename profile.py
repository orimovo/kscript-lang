"""Where a /health request of one KScript worker and of Go spends its time. Only for this branch.

python3 -B profile.py DIR   with DIR/built, DIR/receive, DIR/health-go and DIR/client
"""
import collections, os, re, socket, subprocess as sp, sys, time
from pathlib import Path

ROOT = Path(sys.argv[1]).resolve()
TICK = os.sysconf("SC_CLK_TCK")
SERVERS = {"Go": ["health-go", "{}"],
           "KScript": ["built", "--serve", "--listen", "{}"],
           "KScript receive only": ["receive", "--serve", "--listen", "{}"]}


def free():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return "%s:%d" % s.getsockname()


def ask(addr, reply=True):
    host, port = addr.split(":")
    with socket.create_connection((host, int(port)), timeout=60) as c:
        c.sendall(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        data = b""
        while part := c.recv(65536):
            data += part
    if reply:
        assert data.startswith(b"HTTP/1.1 200 "), data[:200]


def start(name, wrap=()):
    addr = free()
    cmd = [str(ROOT / SERVERS[name][0]), *[a.replace("{}", addr) for a in SERVERS[name][1:]]]
    p = sp.Popen([*wrap, *cmd], cwd=ROOT, stdout=sp.DEVNULL, stderr=(ROOT / "server.log").open("wb"))
    for _ in range(600):
        try:
            ask(addr, name != "KScript receive only")
            return p, addr
        except OSError:
            if p.poll() is not None:
                break
            time.sleep(.05)
    p.kill()
    raise SystemExit(f"{name} did not start: " + (ROOT / "server.log").read_text()[-2000:])


def load(addr, count=2048):
    return sp.check_output([str(ROOT / "client"), addr, "8", str(count)], timeout=60)


def spent(pid):
    """User and system seconds of all threads."""
    f = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(f[11]) / TICK, int(f[12]) / TICK


def times():
    print("\n== processor time of a request, 8 clients, one KScript worker (microseconds)")
    for round_ in range(3):
        for name in ("Go", "KScript"):
            p, addr = start(name)
            load(addr)
            before, began, n = spent(p.pid), time.monotonic(), 0
            while time.monotonic() - began < 8:
                load(addr)
                n += 2048
            after = spent(p.pid)
            user, system = ((b - a) / n * 1e6 for a, b in zip(before, after))
            print(f"TIME round {round_} {name:8} user {user:6.1f} system {system:6.1f} total {user + system:6.1f}  ({n} requests)")
            p.kill()
            p.wait()


def sampled():
    """cpu-clock needs no hardware counter and sees the kernel too."""
    for name in ("Go", "KScript"):
        p, addr = start(name)
        load(addr)
        data = str(ROOT / f"perf-{name}.data")
        errors = ROOT / f"perf-{name}.err"
        rec = sp.Popen(["sudo", "perf", "record", "-e", "cpu-clock", "-F", "20000", "-g", "-p", str(p.pid), "-o", data, "--", "sleep", "12"],
                       stdout=sp.DEVNULL, stderr=errors.open("wb"))
        while rec.poll() is None:
            load(addr)
        p.kill()
        p.wait()
        print(f"\n== PERF {name}, record said: {errors.read_text()[-600:]}")
        for title, args in (("by part", ["--no-children", "--sort", "dso"]), ("by thread", ["--no-children", "--sort", "comm"]),
                            ("self", ["--no-children", "--sort", "dso,sym"]), ("with what it calls", ["--children", "--sort", "sym"])):
            out = sp.run(["sudo", "perf", "report", "-i", data, "--stdio", "-g", "none", *args], capture_output=True, text=True)
            rows = [l for l in out.stdout.splitlines() if l.strip() and not l.startswith("#")]
            print(f"\n== PERF {name}, {title} (exit {out.returncode}) {out.stderr[-600:] if not rows else ''}")
            print("\n".join("PF " + l[:200] for l in rows[:60]))


def read(path, cost):
    names, fn, skip = {}, None, False

    def name(text):
        m = re.match(r"\((\d+)\)\s*(.*)", text)
        if not m:
            return text
        if m[2]:
            names[m[1]] = m[2]
        return names.get(m[1], m[1])

    for line in open(path, errors="replace"):
        line = line.rstrip("\n")
        if line.startswith("fn="):
            fn = name(line[3:])
        elif line.startswith("cfn="):
            name(line[4:])
        elif line.startswith("calls="):
            skip = True
        elif line and (line[0].isdigit() or line[0] in "+-*"):
            if skip:
                skip = False
                continue
            parts = line.split()
            if len(parts) > 1:
                cost[re.sub(r"'\d+$", "", fn)] += int(parts[1])


def counted(count=2000):
    for name in SERVERS:
        out = ROOT / ("cg-" + name.replace(" ", "-"))
        out.mkdir(exist_ok=True)
        wrap = ["valgrind", "--tool=callgrind", "--smc-check=all", "--main-stacksize=67108864",
                "--max-stackframe=33554432", f"--callgrind-out-file={out}/cg", f"--log-file={out}/valgrind.log"]
        try:
            p, addr = start(name, wrap)
            reply = name != "KScript receive only"
            for _ in range(200):
                ask(addr, reply)
            sp.run(["callgrind_control", "-z", str(p.pid)], check=True, stdout=sp.DEVNULL)
            for _ in range(count):
                ask(addr, reply)
            time.sleep(1)
            sp.run(["callgrind_control", "-d", "counted", str(p.pid)], check=True, stdout=sp.DEVNULL)
            p.kill()
            p.wait()
        except (SystemExit, OSError, AssertionError, sp.CalledProcessError) as e:
            print(f"\n== INSTRUCTIONS {name}: FAILED {e}")
            print((out / "valgrind.log").read_text()[-2000:] if (out / "valgrind.log").exists() else "")
            continue
        cost = collections.Counter()
        for part in out.glob("cg.*"):
            read(part, cost)
        print(f"\n== INSTRUCTIONS {name}: total per request {sum(cost.values()) / count:.0f}")
        for f, v in cost.most_common(60):
            print(f"IR {name} | {v / count:8.0f} | {f[:180]}")


sampled()
