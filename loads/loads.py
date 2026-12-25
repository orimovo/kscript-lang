"""Other loads, one compiler beside the other: loads.py CLI..."""
import base64, os, random, shutil, socket, statistics as st, struct, subprocess as sp, sys, tempfile, threading, time
from pathlib import Path
threading.excepthook = lambda a: (print(repr(a.exc_value)[:300], flush=True), os._exit(1))
SRC = Path(__file__).parent
UP = ("GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n"
      "Sec-WebSocket-Key: " + base64.b64encode(bytes(16)).decode() + "\r\n\r\n").encode()
def upto(c, n):
    got = 0
    while got < n:
        part = c.recv(1 << 20)
        if not part: raise SystemExit("cut off")
        got += len(part)
    return got
def get(at, raw, least, end=b''):
    with socket.create_connection(at, timeout=20) as c:
        c.sendall(raw)
        got = b"" 
        n = 0
        while part := c.recv(1 << 20):
            n += len(part); got = got or part
        assert got.startswith(b"HTTP/1.1 200") and n > least and (n > 9999 or got.endswith(end)), (got[:80], n)
SMALL = b"GET /s HTTP/1.1\r\nHost: x\r\n\r\n"
PAGE = b"GET /page HTTP/1.1\r\nHost: x\r\n\r\n"
POST = b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 900000\r\n\r\n" + b"x" * 900000
def small(at): get(at, SMALL, 40)
def page(at): get(at, PAGE, 900000)
def body(at): get(at, POST, 40, b'900000')
def ws(at):
    with socket.create_connection(at, timeout=20) as c:
        c.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        c.sendall(UP)
        got = b""
        while b"\r\n\r\n" not in got: got += c.recv(4096)
        frame = b"\x81\x85" + bytes(4) + b"hello"
        for _ in range(100):
            c.sendall(frame); upto(c, 7)
def many(at, job, clients, each):
    def run():
        for _ in range(each): job(at)
    ts = [threading.Thread(target=run) for _ in range(clients)]
    t = time.perf_counter(); [x.start() for x in ts]; [x.join() for x in ts]
    return (time.perf_counter() - t) / clients / each * 1e6
def with_slow(at):
    held = []
    for i in range(32):
        c = socket.create_connection(at); c.sendall([SMALL[:9], POST[:5000], PAGE][i % 3]); held.append(c)
    time.sleep(0.05)
    v = many(at, small, 1, 100)
    for c in held: c.close()
    return v
LOADS = {"one 900 KB body": lambda a: many(a, body, 1, 20), "one 900 KB reply": lambda a: many(a, page, 1, 20),
         "8 clients, 900 KB bodies": lambda a: many(a, body, 8, 5), "8 clients, 900 KB replies": lambda a: many(a, page, 8, 5),
         "100 messages on a WebSocket": lambda a: many(a, ws, 1, 3), "8 WebSockets, 100 messages": lambda a: many(a, ws, 8, 1),
         "small, beside 32 slow clients": with_slow}
apps = {}
for cli in sys.argv[1:]:
    d = Path(tempfile.mkdtemp()); shutil.copytree(SRC, d / "p"); p = d / "p"
    cli = str(Path(cli).resolve()); env = dict(os.environ, KSCRIPT_HOME=str(d / "home"))
    for cmd in (["lock", "main.kscript"], ["build", "main.kscript", "--out", str(d / "app"), "--locked"]):
        r = sp.run([cli, *cmd], cwd=p, env=env, capture_output=True, text=True)
        if r.returncode: raise SystemExit(r.stdout + r.stderr)
    apps[Path(cli).parent.name if Path(cli).name == 'kscript' else Path(cli).name] = d / "app"
for workers in (1, 4):
    res = {(l, a): [] for l in LOADS for a in apps}
    for trial in range(int(os.environ.get("TRIALS", 15))):
        order = list(apps); random.shuffle(order)
        srv = {}
        for a in order:
            pr = sp.Popen([apps[a], "--serve", "--listen", "127.0.0.1:0", "--workers", str(workers), "--socket-per-ip", "128"], stderr=sp.PIPE, stdout=sp.DEVNULL, text=True)
            line = pr.stderr.readline()
            if not line.startswith("LISTENING "): raise SystemExit(line + pr.stderr.read())
            threading.Thread(target=lambda e=pr.stderr: e.read(), daemon=True).start()
            h, p = line.split()[1].rsplit(":", 1); srv[a] = (pr, (h, int(p)))
        for l, job in LOADS.items():
            for a in random.sample(order, len(order)): res[l, a].append(job(srv[a][1]))
        for pr, _ in srv.values(): pr.kill(); pr.wait()
    print(f"\n== {workers} worker(s), microseconds for one, median (25% to 75%)")
    for l in LOADS:
        out = []
        for a in apps:
            v = sorted(res[l, a]); q = st.quantiles(v, n=4); out.append(f"{a} {q[1]:9.0f} ({q[0]:.0f} to {q[2]:.0f})")
        first = res[l, list(apps)[0]]
        out += [f"{100 * (st.median(x / y for x, y in zip(res[l, a], first)) - 1):+.1f}%" for a in list(apps)[1:]]
        print(f"{l:30}", " | ".join(out), flush=True)
