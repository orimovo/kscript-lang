"""Memory of a /health server with 1, 2 and 4 workers, at rest and under load. Only for this branch.

python3 -B mem.py DIR   with DIR/built and DIR/client
"""
import json, socket, statistics, subprocess as sp, sys, threading, time
from pathlib import Path

ROOT = Path(sys.argv[1]).resolve()
FIELDS = ("Rss", "Pss", "Private_Dirty")


def read(pid):
    rows = Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
    return {f: int(next(l.split()[1] for l in rows if l.startswith(f + ":"))) for f in FIELDS}


def load(addr, count=4096):
    out = json.loads(sp.check_output([str(ROOT / "client"), addr, "8", str(count)], timeout=60))
    assert not out["errors"], out["errors"][:2]


def once(workers):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        addr = "%s:%d" % s.getsockname()
    cmd = [str(ROOT / "built"), "--serve", *(["--workers", str(workers)] if workers else []), "--listen", addr]
    p = sp.Popen(cmd, cwd=ROOT, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    for _ in range(600):
        try:
            load(addr, 8)
            break
        except (AssertionError, sp.CalledProcessError):
            time.sleep(.05)
    time.sleep(2)
    rest = read(p.pid)
    peak, done = dict(rest), threading.Event()

    def watch():
        while not done.is_set():
            now = read(p.pid)
            for f in FIELDS:
                peak[f] = max(peak[f], now[f])
            time.sleep(.02)

    t = threading.Thread(target=watch)
    t.start()
    began = time.monotonic()
    while time.monotonic() - began < 6:
        load(addr)
    done.set()
    t.join()
    time.sleep(2)
    after = read(p.pid)
    threads = len(list(Path(f"/proc/{p.pid}/task").iterdir()))
    p.kill()
    p.wait()
    return rest, peak, after, threads


found = {}
for r in range(5):
    for workers in (0, 1, 2, 4):
        found.setdefault(workers, []).append(once(workers))
for workers, rows in found.items():
    name = "nothing said" if not workers else f"--workers {workers}"
    for i, when in enumerate(("at rest", "peak under load", "2 s after load")):
        v = {f: statistics.median(row[i][f] for row in rows) for f in FIELDS}
        print(f"MEM {name} | {when} | Rss {v['Rss']} Pss {v['Pss']} Private_Dirty {v['Private_Dirty']} KiB | threads {rows[0][3]}")
