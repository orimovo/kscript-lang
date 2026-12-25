# attack.py KSCRIPT LABEL [CASE..]: the same attacks on a server of this compiler, with one and four workers
import os, re, resource, signal, socket, struct, subprocess, sys, threading, time, pathlib
K, LABEL = sys.argv[1], sys.argv[2]; ONLY = sys.argv[3:]
HERE = pathlib.Path(__file__).resolve().parent; D = HERE / "apps" / LABEL
LINUX = sys.platform == "linux"
resource.setrlimit(resource.RLIMIT_NOFILE, (8192, resource.getrlimit(resource.RLIMIT_NOFILE)[1]))
def q(v, s): v = sorted(v); return v[min(len(v)-1, int(len(v)*s))] if v else float("nan")
class Server:
    def __init__(self, way, workers, *more):
        s = socket.socket(); s.bind(("127.0.0.1", 0)); self.at = s.getsockname(); s.close()
        cmd = [str(D/"built")] if way == "app" else [K, "run", str(D/"app.kscript")]
        self.log = open(D/"log", "wb+")
        self.p = subprocess.Popen(cmd + ["--serve", "--listen", "%s:%d" % self.at, "--workers", str(workers), *more] + (["--locked"] if way != "app" else []),
                                  stdout=self.log, stderr=self.log, cwd=D)
        for _ in range(400):
            try: self.ask(); break
            except OSError: time.sleep(.02)
        else: raise SystemExit("no start: " + open(D/"log").read()[:500])
    def conn(self, t=15):
        c = socket.create_connection(self.at, timeout=t); c.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1); return c
    def ask(self, path="/health", t=15):
        with self.conn(t) as c:
            c.sendall(f"GET {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n".encode()); return drain(c)
    def cpu(self):
        out = subprocess.run(["ps", "-o", "time=", "-p", str(self.p.pid)], capture_output=True, text=True).stdout.strip() if not LINUX else None
        if LINUX:
            f = open(f"/proc/{self.p.pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11])+int(f[12]))/os.sysconf("SC_CLK_TCK")
        m, s = out.rsplit(":", 1); return int(m)*60+float(s)
    def __enter__(self): return self
    def __exit__(self, *a):
        if self.p.poll() is None: self.p.kill()
        self.p.wait()
def drain(c):
    data = b""
    while (b := c.recv(65536)): data += b
    return data
def whole(data):
    head, _, body = data.partition(b"\r\n\r\n"); m = re.search(rb"(?i)content-length: (\d+)", head)
    return bool(m) and int(m[1]) == len(body) and head[9:12] or b"CUT"
class Load:
    def __init__(self, s, n, path="/health"): self.s, self.n, self.path, self.stop, self.count, self.bad, self.ms = s, n, path, False, 0, {}, []
    def one(self):
        while not self.stop:
            t = time.perf_counter()
            try: r = whole(self.s.ask(self.path))
            except OSError as e: r = type(e).__name__.encode()
            self.ms.append((time.perf_counter()-t)*1000)
            self.count += 1
            if r != b"200": self.bad[r] = self.bad.get(r, 0)+1
    def __enter__(self): self.t = [threading.Thread(target=self.one) for _ in range(self.n)]; [t.start() for t in self.t]; self.at = time.time(); return self
    def __exit__(self, *a): self.took = time.time()-self.at; self.stop = True; [t.join() for t in self.t]
def split(s, n, gap):
    ms = []
    for _ in range(n):
        with s.conn() as c:
            c.sendall(b"GET /health HTTP/1.1\r\nHost: a"); time.sleep(gap); t = time.perf_counter()
            c.sendall(b"\r\nConnection: close\r\n\r\n"); assert whole(drain(c)) == b"200"; ms.append((time.perf_counter()-t)*1000)
    return ms
def show(v): return f"p50 {q(v,.5):7.2f} p95 {q(v,.95):7.2f} max {max(v):7.2f} ms"
def until_end(s, first, n, drip=None, limit=20):
    """when the server ends each of n clients that send this and then (nearly) nothing"""
    out = []
    def one():
        with s.conn(limit) as c:
            t = time.time(); c.sendall(first); got = b""
            if drip: c.settimeout(.25)
            while time.time()-t < limit:
                try: b = c.recv(4096)
                except socket.timeout:
                    try: c.sendall(drip)
                    except OSError: break
                    continue
                except OSError: break
                if not b: break
                got += b
            out.append((round(time.time()-t, 2), got[9:12]))
    ts = [threading.Thread(target=one) for _ in range(n)]; [t.start() for t in ts]; [t.join() for t in ts]
    return f"{min(out)[0]} to {max(out)[0]} s, {sorted(set(o[1] for o in out))}"
def c_split(way, w):
    with Server(way, w) as s:
        yield "split head, idle", show(split(s, 150, .001))
        yield "split head 20 ms, idle", show(split(s, 60, .02))
        with Load(s, 8) as l: v = split(s, 200, .001)
        yield "split head, 8 busy clients", show(v)
        with Load(s, 8) as l: v = split(s, 100, .006)
        yield "split head 6 ms, 8 busy clients", show(v) + f" bad {l.bad}"
        with Load(s, 8, "/work") as l: v = split(s, 60, .006)
        yield "split head 6 ms, 8 clients with work", show(v) + f" bad {l.bad}"
def c_slow(way, w):
    with Server(way, w) as s:
        half = b"GET /health HTTP/1.1\r\nHost: a"
        yield "head that stops, idle", until_end(s, half, 20)
        yield "head that drips, idle", until_end(s, half, 20, b"a")
        yield "silent, idle", until_end(s, b"", 20)
        body = b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 20000\r\n\r\nabc"
        yield "body that drips, idle", until_end(s, body, 20, b"a")
        with Load(s, 8) as l:
            yield "head that stops, busy", until_end(s, half, 20)
            yield "body that drips, busy", until_end(s, body, 20, b"a")
        yield "beside them", f"{l.count/l.took:.0f}/s, {show(l.ms)}, bad {l.bad}"
def c_half(way, w):
    with Server(way, w) as s:
        got = {}
        for what, data in {"whole": b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n", "half head": b"GET /big HTTP/1.1\r\nHo", "half body": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 10\r\n\r\nabc", "nothing": b""}.items():
            for _ in range(20):
                with s.conn() as c:
                    c.sendall(data); c.shutdown(socket.SHUT_WR); t = time.time()
                    try: r = whole(drain(c))
                    except OSError as e: r = type(e).__name__
                    got.setdefault(what, set()).add((r, time.time()-t > .3))
        yield "half closed (answer, slow)", str(got)
def c_flood(way, w):
    for more, n in (((), 3000), (("--socket-per-ip", "16"), 3000)):
        for gap, path in ((False, "/health"),):
            with Server(way, w, *more) as s:
                got, lock = {}, threading.Lock()
                def one(k):
                    for _ in range(k):
                        try:
                            r = whole(s.ask(path, 30))
                        except OSError as e: r = type(e).__name__.encode()
                        with lock: got[r] = got.get(r, 0)+1
                t = time.time(); ts = [threading.Thread(target=one, args=(n//200,)) for _ in range(200)]; [x.start() for x in ts]; [x.join() for x in ts]
                yield f"200 clients {' '.join(more)}", f"{n/(time.time()-t):.0f}/s {got}"
                ok = whole(s.ask()); yield "  after it", str(ok)
    with Server(way, w, "--socket-per-ip", "16") as s:
        # silent ones that stay, from one address, and then one that asks
        held = []
        for _ in range(600):
            try: held.append(s.conn())
            except OSError: break
        time.sleep(.3); codes = {}
        for c in held:
            c.setblocking(False)
            try: r = c.recv(100)[9:12]
            except BlockingIOError: r = "open"
            except OSError as e: r = type(e).__name__
            codes[r] = codes.get(r, 0)+1
        yield "600 silent, one address, 16 each", str(codes)
        [c.close() for c in held]; t = time.time()
        r = None
        while time.time()-t < 10 and r != b"200":
            try: r = whole(s.ask())
            except OSError as e: r = type(e).__name__
        yield "  all leave, next answer after", f"{(time.time()-t)*1000:.1f} ms"
    with Server(way, w) as s:
        stop = []
        def silent():
            while not stop:
                try: c = s.conn(); c.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0)); c.close()
                except OSError: pass
        ts = [threading.Thread(target=silent) for _ in range(6)]; [t.start() for t in ts]
        with Load(s, 2) as l: time.sleep(3)
        stop.append(1); [t.join() for t in ts]
        yield "2 clients beside 6 that connect and leave", f"{l.count/l.took:.0f}/s, {show(l.ms)}, bad {l.bad}"
def c_many(way, w):
    with Server(way, w) as s:
        for n, path in ((64, "/health"), (64, "/work"), (24, "/big")):
            with Load(s, n, path) as l: time.sleep(3)
            yield f"{n} clients {path}", f"{l.count/l.took:.0f}/s, {show(l.ms)}, bad {l.bad}"
def c_memory(way, w):
    for m in ("32MB", "64MB"):
        with Server(way, w, "--memory", m) as s:
            with Load(s, 16, "/hold") as l: time.sleep(4)
            yield f"--memory {m}, 16 clients /hold", f"{l.count/l.took:.0f}/s, {show(l.ms)}, bad {l.bad}"
            with Load(s, 16, "/big") as l: time.sleep(3)
            yield f"--memory {m}, 16 clients /big", f"{l.count/l.took:.0f}/s, {show(l.ms)}, bad {l.bad}"
def c_stop(way, w):
    for sig in (signal.SIGTERM, signal.SIGINT):
        for n in (0, 16):
            with Server(way, w) as s:
                with Load(s, n, "/work") as l:
                    held = [s.conn() for _ in range(5)]; held[0].sendall(b"GET /he"); time.sleep(.5)
                    l.stop = True; t = time.time(); s.p.send_signal(sig)
                    try: code = s.p.wait(12)
                    except subprocess.TimeoutExpired: code = "HANGS"
                    took = time.time()-t
                yield f"{sig.name}, {n} clients", f"{code} after {took:.2f} s"
def c_idle(way, w):
    with Server(way, w) as s:
        def rest(what, sec=5):
            a = s.cpu(); time.sleep(sec); return what, f"{(s.cpu()-a)/sec*100:.2f}% of a processor"
        yield rest("at rest")
        with Load(s, 8) as l: time.sleep(1)
        time.sleep(1); yield rest("at rest after work")
        a = s.conn(); a.sendall(b"GET /he"); yield rest("one half head", 4); a.close()
        c = [s.conn() for _ in range(30)]; yield rest("30 silent", 4); [x.close() for x in c]
        r = s.conn(); r.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096); r.sendall(b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n"); time.sleep(.5)
        yield rest("one reply that nobody reads", 4); r.close()
def c_reader(way, w):
    with Server(way, w) as s:
        out = []
        def one():
            c = socket.socket(); c.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096); c.settimeout(40); c.connect(s.at)
            c.sendall(b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n"); t = time.time()
            while time.time()-t < 40:
                # ended once a write fails or the peer's reset shows
                time.sleep(.1)
                e = c.getsockopt(socket.SOL_SOCKET, socket.SO_ERROR)
                if LINUX:
                    st = c.getsockopt(socket.IPPROTO_TCP, 11, 1)[0]
                    if st != 1: break
                else:
                    try: c.send(b"x")
                    except OSError: break
            out.append(round(time.time()-t, 1)); c.close()
        ts = [threading.Thread(target=one) for _ in range(8)]; [t.start() for t in ts]; [t.join() for t in ts]
        yield "8 that read nothing end after", f"{min(out)} to {max(out)} s"
        # one that reads steadily but slowly gets all of it
        with s.conn(60) as c:
            c.sendall(b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n"); data = b""; t = time.time()
            while (b := c.recv(30000)): data += b; time.sleep(.05)
        yield "steady slow reader", f"{whole(data)} after {time.time()-t:.1f} s"
def c_smuggle(way, w):
    with Server(way, w) as s:
        G = b"GET /big HTTP/1.1\r\nHost: evil\r\n\r\n"
        cases = {
            "CL.TE": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 6\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\nG",
            "TE.CL": b"POST /echo HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\nContent-Length: 4\r\n\r\n5c\r\n" + G + b"0\r\n\r\n",
            "two CL": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 0\r\nContent-Length: %d\r\n\r\n" % len(G) + G,
            "two equal CL": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\nContent-Length: 3\r\n\r\nabc" + G,
            "CL +3": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: +3\r\n\r\nabc" + G,
            "CL list": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 3, 3\r\n\r\nabc" + G,
            "CL space": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length : 3\r\n\r\nabc" + G,
            "folded": b"POST /echo HTTP/1.1\r\nHost: a\r\nX: a\r\n Content-Length: 3\r\n\r\nabc" + G,
            "bare LF": b"POST /echo HTTP/1.1\nHost: a\nContent-Length: 3\n\nabc" + G + b"\r\n\r\n",
            "NUL": b"GET /health HTTP/1.1\r\nHost: a\r\nX: a\0b\r\n\r\n" + G,
            "pipelined": b"GET /health HTTP/1.1\r\nHost: a\r\n\r\n" + G,
            "pipelined body": b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\n\r\nabc" + G,
            "keep-alive": b"GET /health HTTP/1.1\r\nHost: a\r\nConnection: keep-alive\r\n\r\n" + G,
            "GET with body": b"GET /health HTTP/1.1\r\nHost: a\r\nContent-Length: %d\r\n\r\n" % len(G) + G,
        }
        for what, data in cases.items():
            seen = set()
            for cut in (None, 10, data.index(b"\n\r\n" if b"\n\r\n" in data else b"\n\n")+3, len(data)-3):
                for _ in range(3):
                    with s.conn() as c:
                        if cut: c.sendall(data[:cut]); time.sleep(.004); 
                        try: c.sendall(data[cut or 0:]); r = drain(c)
                        except OSError as e: r = type(e).__name__.encode()
                    seen.add((r[9:12] if r[:4] == b"HTTP" else r[:20], r.count(b"HTTP/1.1 "), len(r.partition(b"\r\n\r\n")[2]) < 100))
            yield what, str(sorted(seen))
        # a second request on the same connection, after the first answer
        seen = set()
        for _ in range(50):
            with s.conn() as c:
                c.sendall(b"GET /health HTTP/1.1\r\nHost: a\r\nConnection: keep-alive\r\n\r\n"); r = drain(c)
                try: c.sendall(G); r2 = drain(c)
                except OSError as e: r2 = b"closed"
                seen.add((whole(r), r2 if r2 == b"closed" else (b"empty" if not r2 else r2[:12])))
        yield "second request after the answer", str(seen)
def c_cut(way, w):
    with Server(way, w) as s:
        got, sizes, lock = {}, set(), threading.Lock()
        def one(i):
            for j in range(25):
                try:
                    with s.conn(30) as c:
                        if (i+j) % 3 == 0: c.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 8192)
                        c.sendall(b"GET /big HTTP/1.1\r\nHost: a\r\n\r\n"); data = b""
                        while (b := c.recv(70000)):
                            data += b
                            if (i+j) % 4 == 0: time.sleep(.001)
                    r = whole(data)
                except OSError as e: r = type(e).__name__.encode()
                with lock: got[r] = got.get(r, 0)+1
        ts = [threading.Thread(target=one, args=(i,)) for i in range(16)]; [t.start() for t in ts]; [t.join() for t in ts]
        yield "400 long replies, some slow", str(got)
        got.clear(); body = b"x"*700000
        def post(i):
            for j in range(12):
                try:
                    with s.conn(30) as c:
                        c.sendall(b"POST /echo HTTP/1.1\r\nHost: a\r\nContent-Length: %d\r\n\r\n" % len(body)); c.sendall(body); r = drain(c).rpartition(b"\r\n\r\n")[2]
                except OSError as e: r = type(e).__name__.encode()
                with lock: got[r] = got.get(r, 0)+1
        ts = [threading.Thread(target=post, args=(i,)) for i in range(16)]; [t.start() for t in ts]; [t.join() for t in ts]
        yield "192 bodies of 700,000", str(got)
ATK = str(HERE/("atk-linux" if LINUX else "atk-mac"))
def atk(s, *a): return subprocess.run([ATK, "%s:%d" % s.at, *map(str, a)], capture_output=True, text=True).stdout.strip()
def c_gsplit(way, w):
    with Server(way, w) as s:
        for n, gap, c, path in ((300, 1000, 0, "/health"), (300, 1000, 8, "/health"), (300, 6000, 8, "/health"), (150, 6000, 8, "/work"), (150, 1000, 8, "/work"), (200, 6000, 64, "/health")):
            yield f"split head {gap/1000:.0f} ms, {c} on {path}", atk(s, "split", n, gap, c, path)
def c_gload(way, w):
    with Server(way, w) as s:
        for c, path in ((1, "/health"), (8, "/health"), (64, "/health"), (200, "/health"), (16, "/work"), (24, "/big")):
            yield f"{c} on {path}", atk(s, "load", 3, c, path)
def c_gburst(way, w):
    for more in ((), ("--socket-per-ip", "16")):
        with Server(way, w, *more) as s:
            for n in (300, 2000):
                yield f"burst of {n} {' '.join(more)}", atk(s, "burst", n, "/health")
def c_gflood(way, w):
    with Server(way, w) as s:
        for f in (4, 32): yield f"{f} that come and leave, 4 on /health", atk(s, "flood", 3, f, 4, "/health")
        for h in (32, 200): yield f"{h} that say nothing, 8 on /health", atk(s, "held", 3, h, 8, "/health")
    with Server(way, w, "--socket-per-ip", "16") as s:
        for f in (100, 300): yield f"{f} at once that say nothing until refused", atk(s, "refused", 3, f, 0, "/health").split(";")[0]
def c_gsparse(way, w):
    with Server(way, w) as s:
        for c in (2, 5, 12): yield f"{c} now and then", atk(s, "sparse", 8, c, 400)
def c_gmemory(way, w):
    for m in ("32MB", "64MB", "128MB"):
        with Server(way, w, "--memory", m) as s:
            for path in ("/hold", "/big"): yield f"--memory {m}, 16 on {path}", atk(s, "load", 4, 16, path)
CASES = {k[2:]: v for k, v in list(globals().items()) if k.startswith("c_")}
if __name__ == "__main__":
    for name, case in CASES.items():
        if name not in ONLY: continue
        for way in os.environ.get("WAYS", "app").split():
            for w in map(int, os.environ.get("WORKERS", "1 4").split()):
                try:
                    for what, r in case(way, w): print(f"{LABEL:5}{way:4}w{w} {name:8}{what:42}{r}", flush=True)
                except Exception as e: print(f"{LABEL:5}{way:4}w{w} {name:8}FAILED {e!r}", flush=True)
