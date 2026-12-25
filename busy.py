"""How busy the worker of a KScript /health server is under 8 clients, and what it waits for. Only for this branch.

python3 -B busy.py DIR   with DIR/built, DIR/health-go and DIR/client
"""
import collections, json, os, re, resource, socket, statistics, subprocess as sp, sys, time
from pathlib import Path

ROOT = Path(sys.argv[1]).resolve()
CPUS = os.cpu_count()
TICK = os.sysconf("SC_CLK_TCK")
CLIENTS, COUNT, SECONDS, ROUNDS = 8, 4096, 6, 5
SERVERS = {"Go": ["health-go", "{}"],
           "KScript 1 worker": ["built", "--serve", "--listen", "{}"],
           "KScript 2 workers": ["built", "--serve", "--workers", "2", "--listen", "{}"],
           "KScript 4 workers": ["built", "--serve", "--workers", "4", "--listen", "{}"]}


def free():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return "%s:%d" % s.getsockname()


def load(addr, count=COUNT):
    out = json.loads(sp.check_output([str(ROOT / "client"), addr, str(CLIENTS), str(count)], timeout=60))
    assert not out["errors"] and len(out["latencyNs"]) == count, out["errors"][:2]
    return out


def start(name):
    addr = free()
    cmd = [str(ROOT / SERVERS[name][0]), *[a.replace("{}", addr) for a in SERVERS[name][1:]]]
    p = sp.Popen(cmd, cwd=ROOT, stdout=sp.DEVNULL, stderr=(ROOT / "server.log").open("wb"))
    for _ in range(600):
        try:
            load(addr, 8)
            time.sleep(.3)
            load(addr)
            return p, addr
        except (AssertionError, OSError, sp.CalledProcessError):
            if p.poll() is not None:
                break
            time.sleep(.05)
    p.kill()
    raise SystemExit(f"{name} did not start: " + (ROOT / "server.log").read_text()[-2000:])


def stop(p):
    for pid in processes(p.pid)[1:]:
        try:
            os.kill(pid, 9)
        except ProcessLookupError:
            pass
    p.kill()
    p.wait()


def processes(pid):
    """The server and the worker processes that it started."""
    found = [pid]
    for stat in Path("/proc").glob("[0-9]*/stat"):
        try:
            fields = stat.read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        if int(fields[1]) == pid:
            found.append(int(stat.parent.name))
    return found


def threads(pid):
    """(role, tid) -> ns on a processor, ns waiting for one, times it went to sleep."""
    found = {}
    for proc in processes(pid):
        for task in Path(f"/proc/{proc}/task").iterdir():
            try:
                comm = (task / "comm").read_text().strip()
                on, waiting, _ = map(int, (task / "schedstat").read_text().split())
                sleeps = int((task / "status").read_text().split("\nvoluntary_ctxt_switches:")[1].split()[0])
            except OSError:
                continue
            role = "worker" if comm == "built" and int(task.name) == proc else comm
            found[role, int(task.name)] = (on, waiting, sleeps)
    return found


def idle():
    f = Path("/proc/stat").read_text().split("\n")[0].split()
    return (int(f[4]) + int(f[5])) / TICK


def children():
    u = resource.getrusage(resource.RUSAGE_CHILDREN)
    return u.ru_utime + u.ru_stime


def measure(name):
    p, addr = start(name)
    before, idle0, client0, began, n = threads(p.pid), idle(), children(), time.monotonic(), 0
    while time.monotonic() - began < SECONDS:
        load(addr)
        n += COUNT
    wall = time.monotonic() - began
    after, idle1, client1 = threads(p.pid), idle(), children()
    stop(p)
    delta = {k: tuple((a - b) / d for a, b, d in zip(v, before.get(k, (0, 0, 0)), (1e9, 1e9, 1))) for k, v in after.items()}
    roles = collections.defaultdict(list)
    for (role, _), v in delta.items():
        roles[role].append(v)
    return {"rps": n / wall, "server": sum(v[0] for v in delta.values()) / wall, "client": (client1 - client0) / wall,
            "idle": (idle1 - idle0) / wall,
            "roles": {r: (len(vs), sum(v[0] for v in vs) / len(vs) / wall, sum(v[1] for v in vs) / len(vs) / wall,
                          sum(v[0] for v in vs) / n * 1e6, sum(v[2] for v in vs) / n) for r, vs in roles.items()}}


def table():
    found = collections.defaultdict(list)
    for r in range(ROUNDS):
        order = list(SERVERS)
        for name in order[r % len(order):] + order[:r % len(order)]:
            found[name].append(measure(name))
    med = lambda values: statistics.median(values)
    print(f"\n== {CPUS} processors on the machine, {CLIENTS} clients, medians of {ROUNDS} passes of {SECONDS} s")
    go = med(m["rps"] for m in found["Go"])
    for name, ms in found.items():
        shares = [(m["rps"] / g["rps"] - 1) * 100 for m, g in zip(ms, found["Go"])]
        print(f"ROW {name} | req/s {med(m['rps'] for m in ms):.0f} | to Go {med(shares):+.1f}% ({min(shares):+.1f} to {max(shares):+.1f})"
              f" | processors: server {med(m['server'] for m in ms):.2f}, clients {med(m['client'] for m in ms):.2f}, idle {med(m['idle'] for m in ms):.2f}")
        for role in sorted({r for m in ms for r in m["roles"]}):
            rows = [m["roles"][role] for m in ms if role in m["roles"]]
            count, busy, waiting, us, sleeps = (med(v[i] for v in rows) for i in range(5))
            if busy > .005:
                print(f"THREAD {name} | {role} x{count:.0f} | each: on a processor {100 * busy:.1f}%, waiting for one {100 * waiting:.1f}%"
                      f" | {us:.1f} us and {sleeps:.2f} sleeps a request")


def bursts(trials=12, rounds=4, count=512):
    """The load of the whole comparison: all servers are up, and each is asked 512 requests in turn."""
    rps = collections.defaultdict(list)
    used = collections.defaultdict(lambda: collections.defaultdict(lambda: [0, 0]))
    walls = collections.Counter()
    for t in range(trials):
        order = list(SERVERS)
        order = order[t % len(order):] + order[:t % len(order)]
        up = {name: start(name) for name in order}
        took = collections.Counter()
        for r in range(rounds):
            for name in order[r % len(order):] + order[:r % len(order)]:
                p, addr = up[name]
                before = threads(p.pid)
                out = load(addr, count)
                after = threads(p.pid)
                took[name] += out["wallNs"]
                for key, v in after.items():
                    was = before.get(key, (0, 0, 0))
                    total = used[name][key[0]]
                    total[0] += v[0] - was[0]
                    total[1] += v[1] - was[1]
        for name, ns in took.items():
            rps[name].append(count * rounds * 1e9 / ns)
            walls[name] += ns
        for p, _ in up.values():
            stop(p)
    print(f"\n== bursts of {count} requests, all servers up, {trials} trials of {count * rounds}")
    for name in SERVERS:
        shares = [(a / b - 1) * 100 for a, b in zip(rps[name], rps["Go"])]
        server = sum(on for on, _ in used[name].values()) / walls[name]
        print(f"BROW {name} | req/s {statistics.median(rps[name]):.0f} | to Go {statistics.median(shares):+.1f}% | processors used while loaded: server {server:.2f}")
        for role, (on, waiting) in sorted(used[name].items()):
            if name != "Go" and on / walls[name] > .005:
                many = 3 if role == "built" and name.endswith("4 workers") else 1
                print(f"BTHREAD {name} | {role} x{many} | each: on a processor {100 * on / walls[name] / many:.1f}%, waiting for one {100 * waiting / walls[name] / many:.1f}%")


def reason(stack):
    text = " ".join(stack)
    for title, pattern in (("accept4: no connection waiting", r"sys_accept4|do_accept|inet_csk_accept"),
                           ("lock held by another thread", r"lock_contended|Mutex"),
                           ("condition variable: no request ready", r"Condvar|Sockets::next"),
                           ("reading a socket", r"sys_recvfrom|tcp_recvmsg|sys_read\b"),
                           ("poll or epoll", r"epoll|do_sys_poll|sys_ppoll"),
                           ("timed sleep", r"nanosleep|park_timeout|thread::sleep"),
                           ("page fault or memory", r"mmap|munmap|madvise|page_fault|do_mem_abort"),
                           ("futex, caller unknown", r"futex"),
                           ("socket lock in the kernel", r"lock_sock")):
        if re.search(pattern, text):
            return title
    return "other"


def events(text):
    """(time, cpu, comm, tid, event, detail, stack) of each event of `perf script`."""
    head = re.compile(r"^\s*(.+?)\s+(\d+)\s+\[(\d+)\]\s+([\d.]+):\s+sched:(\w+):\s+(.*)$")
    current = None
    for line in text.splitlines():
        m = head.match(line)
        if m:
            if current:
                yield current
            current = [float(m[4]), int(m[3]), m[1], int(m[2]), m[5], m[6], []]
        elif current and line.strip():
            parts = line.strip().split(None, 1)
            current[6].append(parts[1] if len(parts) > 1 else parts[0])
    if current:
        yield current


SWITCH = [re.compile(r"prev_comm=.*? prev_pid=(\d+) prev_prio=\S+ prev_state=(\S+) ==> next_comm=(.*?) next_pid=(\d+)"),
          re.compile(r"^.*?:(\d+) \[-?\d+\] (\S+) ==> (.*?):(\d+) \[-?\d+\]")]
WAKING = [re.compile(r"comm=.*? pid=(\d+) "), re.compile(r"^.*?:(\d+) \[-?\d+\]")]


def trace(name, seconds=1.5):
    p, addr = start(name)
    roles = {tid: role for role, tid in threads(p.pid)}
    data = str(ROOT / "sched.data")
    rec = sp.Popen(["sudo", "perf", "record", "-a", "-m", "32M", "-g", "-e", "sched:sched_switch", "-e", "sched:sched_waking",
                    "-o", data, "--", "sleep", str(seconds)], stdout=sp.DEVNULL, stderr=(ROOT / "perf.err").open("wb"))
    n, began = 0, time.monotonic()
    while rec.poll() is None:
        load(addr)
        n += COUNT
    traced = n / (time.monotonic() - began)
    stop(p)
    out = sp.run(["sudo", "perf", "script", "-i", data, "-F", "comm,tid,cpu,time,event,trace,ip,sym"],
                 capture_output=True, text=True, errors="replace").stdout
    print(f"\n== TRACE {name}: {traced:.0f} req/s while traced; {(ROOT / 'perf.err').read_text()[-300:]}")
    seen = sorted(events(out), key=lambda e: e[0])
    print(f"events {len(seen)}")
    for e in seen[:6]:
        print("RAW", e[2], e[3], e[4], e[5][:160], "|", " < ".join(e[6][:6])[:200])
    state, since, spans = {}, {}, collections.defaultdict(list)
    wakers, latency, woken_at = collections.Counter(), collections.defaultdict(list), {}
    stacks = collections.defaultdict(collections.Counter)
    running, cpu_time, cpu_since = {}, collections.Counter(), {}
    first, last = seen[0][0], seen[-1][0]
    queued, waited = {}, collections.defaultdict(list)

    def change(tid, now, new):
        if tid in roles:
            if tid in state:
                spans[tid].append((since[tid], now, state[tid]))
            state[tid], since[tid] = new, now

    for now, cpu, comm, tid, event, detail, stack in seen:
        if event == "sched_waking":
            m = next((m for r in WAKING if (m := r.search(detail + " "))), None)
            target = int(m[1]) if m else None
            if target in roles and state.get(target, "").startswith("asleep"):
                wakers[roles[target], state[target], "idle" if tid == 0 else roles.get(tid, comm)] += 1
                change(target, now, "waiting for a processor")
                woken_at[target] = now
                t = re.search(r"target_cpu=(\d+)", detail)
                there = running.get(int(t[1]), "unknown") if t else "unknown"
                queued[target] = (now, "woken, its processor was idle" if there == "idle" else f"woken, its processor ran {there}")
            continue
        m = next((m for r in SWITCH if (m := r.search(detail))), None)
        if not m:
            continue
        prev, prev_state, next_comm, nxt = int(m[1]), m[2], m[3], int(m[4])
        if cpu in cpu_since:
            cpu_time[running[cpu]] += now - cpu_since[cpu]
        running[cpu] = "idle" if nxt == 0 else roles.get(nxt, "clients" if next_comm.startswith("client") else "other programs")
        cpu_since[cpu] = now
        if prev in roles:
            if prev_state.startswith("R"):
                queued[prev] = (now, "pushed off by " + running[cpu])
                change(prev, now, "waiting for a processor")
            else:
                why = "asleep: " + reason(stack)
                stacks[roles[prev], why][" < ".join(s for s in stack[:14] if s != "[unknown]")] += 1
                change(prev, now, why)
        if nxt in roles:
            if nxt in queued:
                at, kind = queued.pop(nxt)
                waited[roles[nxt], kind].append((now - at) * 1e6)
            if nxt in woken_at:
                latency[roles[nxt]].append((now - woken_at.pop(nxt)) * 1e6)
            change(nxt, now, "on a processor")
    for tid in state:
        spans[tid].append((since[tid], last, state[tid]))
    window = last - first
    requests = traced * window
    by_role = collections.defaultdict(list)
    for tid, role in roles.items():
        if spans[tid]:
            by_role[role].append(tid)
    for role, tids in by_role.items():
        total = collections.Counter()
        count = collections.Counter()
        for tid in tids:
            for a, b, what in spans[tid]:
                total[what] += b - a
                count[what] += 1
        whole = sum(total.values())
        print(f"STATE {role} (x{len(tids)}):")
        for what, t in total.most_common():
            print(f"  ST {role} | {what} | {100 * t / whole:.1f}% | {count[what] / requests:.2f} times a request | mean {1e6 * t / count[what]:.1f} us")
    print("CPUS " + ", ".join(f"{k} {v / window:.2f}" for k, v in cpu_time.most_common()))
    for role, values in latency.items():
        values.sort()
        print(f"WAKE {role}: {len(values) / requests:.2f} a request, from waking to running: median {values[len(values) // 2]:.1f} us,"
              f" p90 {values[len(values) * 9 // 10]:.1f} us, sum {sum(values) / requests:.1f} us a request")
    for (role, kind), v in sorted(waited.items(), key=lambda x: (x[0][0], -sum(x[1]))):
        v.sort()
        print(f"QUEUE {role} | {kind} | {len(v) / requests:.2f} a request | median {v[len(v) // 2]:.1f} us, p90 {v[len(v) * 9 // 10]:.1f} us | {sum(v) / requests:.1f} us a request")
    print(f"PERREQ one request every {1e6 / traced:.1f} us")
    for (role, why, by), c in wakers.most_common(14):
        print(f"WAKER {role} | {why} | by {by} | {c / requests:.2f} a request")
    for (role, why), found in stacks.items():
        for stack, c in found.most_common(2):
            print(f"STACK {role} | {why} | {c} | {stack[:700]}")

    # What the accept thread did while a worker had no request.
    waits = ("asleep: condition variable: no request ready", "asleep: futex, caller unknown")
    workers, others = by_role.get("worker", []), by_role.get("kscript-accept", [])
    if len(workers) == 1 and len(others) == 1:
        meanwhile, whole = collections.Counter(), 0
        theirs = spans[others[0]]
        at = 0
        for a, b, what in spans[workers[0]]:
            if what not in waits:
                continue
            whole += b - a
            while at < len(theirs) and theirs[at][1] <= a:
                at += 1
            i = at
            while i < len(theirs) and theirs[i][0] < b:
                c, d, did = theirs[i]
                meanwhile[did] += max(0, min(b, d) - max(a, c))
                i += 1
        print(f"MEANWHILE the worker had no request for {100 * whole / window:.1f}% of the time. The accept thread then was:")
        for did, t in meanwhile.most_common():
            print(f"  MW {did} | {100 * t / whole:.1f}%")


bursts()
table()
trace("KScript 1 worker")
