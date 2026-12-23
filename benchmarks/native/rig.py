"""Measure native builds of the issues application. Usage: rig.py WORK PART..."""
import hashlib, itertools, json, os, pathlib, platform, re, signal, socket, statistics as st, subprocess as sp, sys, time
W = pathlib.Path(sys.argv[1]); PARTS = sys.argv[2:]
ARCH = platform.machine()
MUSL = f"{ARCH}-unknown-linux-musl"
ROUTES = {"html": "/issues?state=open", "template": "/issues-template?state=open", "json": "/api/issues?state=open"}
LTO = ["-C", "lto=fat", "-C", "codegen-units=1"]
VARIANTS = {v: (v, []) for v in ("base", "rules", "html", "both")}
OUT = {}
def note(k, v): OUT[k] = v; print(k, json.dumps(v), flush=True); (W / "results.json").write_text(json.dumps(OUT, indent=1))

WRAP = W / "linker.sh"
WRAP.write_text('#!/bin/sh\na=$1; b=$2; shift 2\nexec /usr/bin/time -a -o "$LINK_LOG" -f "%e %U %S %M" rust-lld "$a" "$b" $FIRST_OBJ "$@"\n'); WRAP.chmod(0o755)
def rustc(src, out, flags, musl=True, strip=True, log=None):
    sysroot = sp.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    host = sp.check_output(["rustc", "-vV"], text=True).split("host: ")[1].split()[0]
    env = dict(os.environ, PATH=f"{sysroot}/lib/rustlib/{host}/bin:" + os.environ["PATH"], LINK_LOG=str(W / "link.log"))
    (W / "link.log").unlink(missing_ok=True)
    cmd = ["/usr/bin/time", "-o", str(W / "rustc.log"), "-f", "%e %U %S %M", "rustc", "--crate-name", "kscript_app", "--edition=2024", "-O", *flags,
           "-C", "overflow-checks=yes", "-C", "debuginfo=0" if strip else "debuginfo=1", "-C", "strip=symbols" if strip else "strip=none"]
    if musl: cmd += [f"--target={MUSL}", "-C", "linker-flavor=ld.lld", "-C", f"linker={WRAP}"]
    out.unlink(missing_ok=True)
    sp.run([*cmd, str(src), "-o", str(out)], check=True, env=env)
    def read(f): e, u, s, m = map(float, f.read_text().split()[-4:]); return dict(wallS=e, cpuS=u + s, peakKiB=m)
    return dict(rustc=read(W / "rustc.log"), linker=read(W / "link.log") if musl else None)

PORT = 8080
class Server:
    def __init__(s, app, workers=1, wrap=(), pin=None):
        cmd = [*wrap, str(app), "--serve", "--listen", f"127.0.0.1:{PORT}", "--workers", str(workers)]
        if pin: cmd = ["taskset", "-c", pin, *cmd]
        s.p = sp.Popen(cmd, stdout=sp.DEVNULL, stderr=sp.PIPE)
        for _ in range(3000):
            try: socket.create_connection(("127.0.0.1", PORT), 1).close(); break
            except OSError:
                if s.p.poll() is not None: raise RuntimeError(s.p.stderr.read()[:600])
                time.sleep(.01)
    def __enter__(s): return s
    def __exit__(s, *_):
        s.p.send_signal(signal.SIGTERM); s.p.wait(60)
    def peak(s):
        t = pathlib.Path(f"/proc/{s.p.pid}/status").read_text()
        return {k: int(re.search(k + r":\s+(\d+)", t)[1]) for k in ("VmHWM", "RssAnon")}
    def load(s, route, clients, warm, total, pin=None):
        cmd = [str(W / "load"), f"127.0.0.1:{PORT}", ROUTES[route], *map(str, (clients, warm, total))]
        if pin: cmd = ["taskset", "-c", pin, *cmd]
        return json.loads(sp.check_output(cmd, env=dict(os.environ, SERVER_PID=str(s.p.pid))))

sp.run(["rustc", "-O", "--edition=2024", str(W / "load.rs"), "-o", str(W / "load")], check=True)
note("machine", dict(arch=ARCH, cpus=os.cpu_count(), cpu=re.findall(r"model name\s*: (.*)", open("/proc/cpuinfo").read())[:1], memKiB=int(open("/proc/meminfo").read().split()[1]), rustc=sp.check_output(["rustc", "-V"], text=True).strip()))

if "build" in PARTS:
    rows = {v: [] for v in VARIANTS}
    for i in range(5):
        order = list(VARIANTS); order = order[i % 4:] + order[:i % 4]
        for v in order:
            src, flags = VARIANTS[v]
            rows[v].append(rustc(W / f"{src}.rs", W / f"app-{v}", flags))
    for v, r in rows.items():
        note("build " + v, dict(bytes=(W / f"app-{v}").stat().st_size, **{f"{w}.{k}": dict(median=st.median(x[w][k] for x in r), min=min(x[w][k] for x in r), max=max(x[w][k] for x in r)) for w in ("rustc", "linker") for k in ("wallS", "cpuS", "peakKiB")}))

if "serve" in PARTS:
    # The three routes one at a time, one client, every order of the variants.
    rows = {}
    names = list(VARIANTS)
    orders = [names[i:] + names[:i] for i in range(4)]; orders += [o[::-1] for o in orders]
    for order in orders:
        for v in order:
            for route in ROUTES:
                with Server(W / f"app-{v}") as s:
                    r = s.load(route, 1, 500, 5000); r.update(s.peak())
                    assert r["errors"] == 0, r
                    rows.setdefault((v, route), []).append(r)
    for (v, route), r in rows.items():
        note(f"serve {v} {route}", {k: round(st.median(x[k] for x in r), 2) for k in ("p50Us", "p95Us", "p99Us", "serverCpuUs", "userTicks", "sysTicks", "VmHWM", "RssAnon")} | {"cpuMin": min(x["serverCpuUs"] for x in r), "cpuMax": max(x["serverCpuUs"] for x in r)})

def parse(path):
    """Total, inclusive, self and own (inclusive less other KScript functions) instructions."""
    names, own, edges, calls, fn, callee = {}, {}, {}, {}, None, None
    def name(v):
        m = re.match(r"\((\d+)\)(?: (.*))?$", v)
        if m[2]: names[m[1]] = m[2]
        n = re.sub(r"'\d+$", "", names[m[1]])
        m = re.match(r"(?:.*::)?(kscript_app::f\d+)$", n)
        return m[1] if m else n
    for line in open(path):
        line = line.rstrip("\n")
        if line.startswith("fn="): fn = name(line[3:])
        elif line.startswith("cfn="): callee = name(line[4:])
        elif line.startswith("calls="): count = int(line[6:].split()[0]); calls[callee] = calls.get(callee, 0) + count; pending = True; continue
        elif re.match(r"[\d+*-]", line):
            cost = int(line.split()[1]) if len(line.split()) > 1 else 0
            if callee is not None and pending: edges[fn, callee] = edges.get((fn, callee), 0) + cost; callee = None
            else: own[fn] = own.get(fn, 0) + cost
        pending = False
    incl = dict(own)
    alone = dict(own)
    for (a, b), c in edges.items():
        if a != b:
            incl[a] = incl.get(a, 0) + c
            if not re.search(r"::f\d+$", b): alone[a] = alone.get(a, 0) + c
    return sum(own.values()), incl, own, {k: v for k, v in alone.items() if re.search(r"::f\d+$", k)}, calls

def symbols():
    # Keep each generated function out of line so its cost has a name.
    for src in ("base", "both"):
        text = (W / f"{src}.rs").read_text()
        (W / f"{src}-named.rs").write_text(re.sub(r"^fn (f\d+\()", r"#[inline(never)] fn \1", text, flags=re.M))

if "instructions" in PARTS:
    symbols()
    for v in VARIANTS:
        src, flags = VARIANTS[v]
        rustc(W / f"{src}.rs", W / f"exact-{v}", flags, strip=False)
    def grind(app, route, n):
        f = W / "cg.out"; f.unlink(missing_ok=True)
        with Server(app, wrap=["valgrind", "--tool=callgrind", f"--callgrind-out-file={f}", "-q"]) as s:
            assert s.load(route, 1, 0, n)["errors"] == 0
        return parse(f)
    for v in VARIANTS:
        for route in ROUTES:
            a, b = grind(W / f"exact-{v}", route, 50), grind(W / f"exact-{v}", route, 250)
            note(f"instructions {v} {route}", (b[0] - a[0]) / 200)
    for v in ("base", "both"):
        rustc(W / f"{v}-named.rs", W / "named", [], strip=False)
        a, b = grind(W / "named", "template", 50), grind(W / "named", "template", 250)
        for i, kind in ((1, "inclusive"), (4, "calls")):
            per = {k: (n - a[i].get(k, 0)) / 200 for k, n in b[i].items()}
            note(f"{kind} {v} template", dict(sorted(((k, n) for k, n in per.items() if n >= (150 if i < 4 else .5)), key=lambda x: -x[1])[:60]))

if "allocations" in PARTS:
    def dhat(route, n):
        f = W / "dhat.json"; f.unlink(missing_ok=True)
        with Server(W / "gnu", wrap=["valgrind", "--tool=dhat", f"--dhat-out-file={f}", "--num-callers=60", "-q"]) as s:
            assert s.load(route, 1, 0, n)["errors"] == 0
        d = json.loads(f.read_text()); names = d["ftbl"]; sites = {}
        for p in d["pps"]:
            frames = [names[i] for i in p["fs"]]
            chain = [m[1] for x in frames if (m := re.search(r"kscript_app::(f\d+) ", x))]
            leaf = next((m[1] for x in frames if (m := re.search(r": (kscript_app::[^( ]*)", x)) and "meter" not in m[1]), "other")
            for key in {("own", chain[0] if chain else "host"), ("site", (chain[0] if chain else "host") + " " + leaf), *(("incl", c) for c in chain), ("total", "")}:
                q = sites.setdefault(key, [0, 0]); q[0] += p["tbk"]; q[1] += p["tb"]
        return sites
    for v in VARIANTS:
        rustc(W / f"{v}.rs", W / "gnu", [], musl=False, strip=False)
        for route in ROUTES:
            a, b = dhat(route, 50), dhat(route, 250)
            note(f"allocations {v} {route}", {k[1]: [(n[i] - a.get(k, [0, 0])[i]) / 200 for i in (0, 1)] for k, n in b.items() if k[0] == "total"})

if "syscalls" in PARTS:
    for route in ROUTES:
        def trace(n):
            f = W / "strace.out"
            with Server(W / "app-lto", wrap=["strace", "-f", "-c", "-o", str(f)]) as s:
                s.load(route, 1, 0, n); kids = sp.check_output(["pgrep", "-P", str(s.p.pid)], text=True).split()
                os.kill(int(kids[0]), signal.SIGTERM); s.p.wait(20)
            return {m[2]: int(m[1]) for m in re.finditer(r"^\s*[\d.]+\s+[\d.]+\s+\d+\s+(\d+)\s+(?:\d+\s+)?(\w+)$", f.read_text(), re.M) if m[2] != "total"}
        a, b = trace(100), trace(600)
        note(f"syscalls {route}", {k: (v - a.get(k, 0)) / 500 for k, v in b.items() if v - a.get(k, 0) >= 5})

if "workers" in PARTS:
    n = os.cpu_count(); half = max(1, n // 2)
    for label, pins in (("shared", (None, None)), ("split", (f"0-{half - 1}", f"{half}-{n - 1}"))):
        for workers in (1, 2, 4, 8, 16):
            for clients in (1, 2, 4, 8, 16, 32, 64):
                runs = []
                for _ in range(3):
                    with Server(W / "app-lto", workers, pin=pins[0]) as s:
                        r = s.load("html", clients, 200, 8000, pin=pins[1]); r.update(s.peak()); runs.append(r)
                note(f"workers {label} w{workers} c{clients}", {k: round(st.median(x[k] for x in runs), 1) for k in ("rps", "p50Us", "p95Us", "p99Us", "serverCpuUs", "VmHWM", "RssAnon")} | {"errors": sum(x["errors"] for x in runs), "firstError": next((x["firstError"] for x in runs if x["firstError"]), "")})

if "allocators" in PARTS:
    # The same source with each allocator. An object given before the C library's
    # own replaces malloc for the whole program, so the source stays unchanged.
    n = os.cpu_count(); apps = {}
    def add(label, src="both", obj=None, **kw):
        os.environ["FIRST_OBJ"] = str(obj or ""); out = W / f"alloc-{label}"
        apps[label] = out; note(f"alloc build {label}", dict(rustc(W / f"{src}.rs", out, kw.pop("flags", []), **kw), bytes=out.stat().st_size))
        os.environ["FIRST_OBJ"] = ""
    add("musl"); add("glibc", musl=False)
    add("glibc-static", musl=False, flags=["-C", "target-feature=+crt-static"])
    add("musl-cache", src="cached"); add("musl-cache32", src="cached32")
    for lib in ("mimalloc", "jemalloc"):
        if (W / f"{lib}.o").exists(): add(lib, obj=W / f"{lib}.o")
    for app in list(apps):
        try:
            with Server(apps[app], 4) as s:
                r = s.load("html", 4, 0, 200); assert r["errors"] == 0, (app, r)
                note(f"alloc idle {app}", s.peak())
        except (RuntimeError, AssertionError, sp.SubprocessError) as e:
            note(f"alloc broken {app}", str(e)[:300]); del apps[app]
    rows = {}; names = list(apps)
    for turn in range(5):
        for app in names[turn % len(names):] + names[:turn % len(names)]:
            for w, c in ((1, 1), (1, 16), (2, 16), (4, 16), (4, 64)):
                for route in ("html", "template"):
                    with Server(apps[app], w) as s:
                        r = s.load(route, c, 200, 8000); rows.setdefault((app, w, c, route), []).append(r | s.peak())
    for (app, w, c, route), r in rows.items():
        note(f"alloc {route} {app} w{w} c{c}", {k: round(st.median(x[k] for x in r), 1) for k in ("rps", "p50Us", "p99Us", "serverCpuUs", "VmHWM", "RssAnon")} | {"rpsMin": min(x["rps"] for x in r), "rpsMax": max(x["rps"] for x in r), "errors": sum(x["errors"] for x in r)})
