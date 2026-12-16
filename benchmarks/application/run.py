"""Build and compare locked KScript, Go and PHP issue reports on Linux loopback."""
import argparse
from contextlib import ExitStack, contextmanager
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import platform
import shutil
import socket
from statistics import median
import subprocess as sp
import tempfile
import time

HERE = Path(__file__).resolve().parent
HOST = "127.0.0.1"
CLIENTS = (1, 8)
STARTS, ROUNDS, COUNT, WARM = 4, 3, 128, 32
TEXT = "text/plain; charset=utf-8"
HTML = "text/html; charset=utf-8"
GO_BUILD = ["go", "build", "-trimpath", "-ldflags=-s -w"]
COMMANDS = {
    "go": ["./issues", "{}"],
    "php": ["php", "-n", "-d", "expose_php=0", "-S", HOST + ":{}", "issues.php"],
}
for version in ("before", "after"):
    listen = ["--serve", "--listen", HOST + ":{}"]
    COMMANDS[version + "-app"] = [f"./{version}/standalone", *listen]
    COMMANDS[version + "-vm"] = [f"./{version}/kscript", "run", f"{version}/app/issues.kscript",
                                 *listen, "--locked"]


def cases(name):
    """Independent byte expectations. The earlier adapter emits fewer headers."""
    before = name.startswith("before")

    def probe(path, body, mime=TEXT, status=200, method="GET", viewer=None):
        request = f"{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n"
        if viewer:
            request += f"X-Viewer: {viewer}\r\n"
        if method == "POST":
            request += "Content-Length: 0\r\n"
        fields = {"connection": "close", "cache-control": "no-store", "content-type": mime,
                  "x-content-type-options": "nosniff", "content-security-policy": "default-src 'none'"}
        if not before:
            fields.update({"referrer-policy": "no-referrer", "cross-origin-resource-policy": "same-origin",
                           "cross-origin-opener-policy": "same-origin", "x-frame-options": "DENY",
                           "permissions-policy": "camera=(), microphone=(), geolocation=()"})
            if mime == HTML:
                fields["content-security-policy"] += "; frame-ancestors 'none'; form-action 'self'; base-uri 'none'"
        if status == 405:
            fields["allow"] = "GET"
        return dict(request=request + "\r\n", body=body, status=status, headers=fields)

    def pages(path):
        return [
            probe(path + "?state=open",
                  "<!doctype html><h1>A &amp; &lt;B&gt; · 3 issues · 6 points</h1><ol>"
                  "<li>#1 Filter &lt;tags&gt; &amp; links (3)</li><li>#3 Read &quot;notes&quot; (1)</li>"
                  "<li>#5 Sort 雪 (2)</li></ol>", HTML, viewer="A & <B>"),
            probe(path + "?state=closed",
                  "<!doctype html><h1>&#39;Jo&#39; &quot;Q&quot; · 3 issues · 15 points</h1><ol>"
                  "<li>#2 Fix &#39;export&#39; (5)</li><li>#4 Résumé → PDF (8)</li>"
                  "<li>#6 Save A &amp; B (2)</li></ol>", HTML, viewer="'Jo' \"Q\""),
        ]

    checks = [probe("/missing", "Missing", status=404),
              probe("/issues?state=open", "Use GET", status=405, method="POST"),
              probe("/issues?state=open&state=closed", "Invalid state", status=422),
              probe("/api/issues", "Invalid state", status=422)]
    routes = {"health": [probe("/health", "ok")],
              "json": [probe("/api/issues?state=open", '{"count":3,"points":6}', "application/json"),
                       probe("/api/issues?state=closed", '{"count":3,"points":15}', "application/json")],
              "html": pages("/issues")}
    if name.endswith(("-vm", "-app")):
        routes["template"] = pages("/issues-template")
    return checks + [case for group in routes.values() for case in group], routes


def fingerprint(path):
    return dict(bytes=path.stat().st_size, sha256=sha256(path.read_bytes()).hexdigest())


def sources():
    return {file: fingerprint(HERE / file) for file in ("issues.kscript", "issues.go", "issues.php",
                                                        "client.go", "run.py")}


def prepare(work, args):
    os.environ.update(GOPROXY="off", GOENV="off", GOTOOLCHAIN="local", KSCRIPT_ENV="prod",
                      KSCRIPT_HOME=str(work / "config"))
    os.environ.pop("PHP_CLI_SERVER_WORKERS", None)
    for file in sources():
        shutil.copy(HERE / file, work)
    for name in ("issues", "client"):
        sp.run([*GO_BUILD, "-o", name, name + ".go"], check=True, cwd=work)
    artifacts = {name: fingerprint(work / name) for name in ("issues", "client")}
    artifacts["php"] = fingerprint(Path(shutil.which("php")))
    for name in ("before", "after"):
        cli, catalogue = getattr(args, name)
        base = work / name
        base.mkdir()
        shutil.copy(cli, base / "kscript")
        shutil.copy(catalogue, base / "kscript-libraries-v1.json")
        env = dict(os.environ, KSCRIPT_CATALOG=str(base / "kscript-libraries-v1.json"))
        sp.check_output(["./kscript", "make", "app", "--web", "app"], cwd=base, env=env)
        app = base / "app"
        shutil.copy(work / "issues.kscript", app)
        sp.check_output(["../kscript", "lock", "issues.kscript"], cwd=app, env=env)
        sp.check_output(["../kscript", "build", "issues.kscript", "--out", "../standalone", "--locked"],
                        cwd=app, env=env)
        for file in ("kscript", "kscript-libraries-v1.json", "app/kscript.lock", "standalone"):
            artifacts[name + "/" + file] = fingerprint(base / file)
    return artifacts


def rss(pid):
    return int(next(line.split()[1] for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
                    if line.startswith("Rss:")))


def peak(pid):
    return int(next(line.split()[1] for line in Path(f"/proc/{pid}/status").read_text().splitlines()
                    if line.startswith("VmHWM:")))


def rotate(items, n):
    pos = n % len(items)
    return items[pos:] + items[:pos]


def batch(work, port, probes, clients, count):
    raw = sp.check_output(["./client", str(port), str(clients), str(count)], cwd=work,
                          input=json.dumps(probes).encode(), timeout=20)
    return json.loads(raw)


@contextmanager
def server(work, name, info):
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        port = sock.getsockname()[1]
    checks, routes = cases(name)
    command = [arg.format(port) for arg in COMMANDS[name]]
    start = time.perf_counter_ns()
    with sp.Popen(command, cwd=work, stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL) as proc:
        try:
            while True:
                if proc.poll() is not None:
                    raise RuntimeError(f"{name} exited {proc.returncode}")
                try:
                    with socket.create_connection((HOST, port), timeout=3) as c:
                        c.sendall(routes["health"][0]["request"].encode())
                        raw = c.makefile("rb").read(8193)
                        if not raw.startswith(b"HTTP/1.1 200 ") or not raw.endswith(b"\r\n\r\nok"):
                            raise ValueError(f"{name} failed readiness: {raw[:500]}")
                    break
                except ConnectionRefusedError:
                    if time.perf_counter_ns() - start > 5_000_000_000:
                        raise
                    time.sleep(.001)
            info["readyNs"] = time.perf_counter_ns() - start
            info["readyKiB"] = rss(proc.pid)
            batch(work, port, checks, 1, len(checks))
            for probes in routes.values():
                batch(work, port, probes, 1, WARM)
            info["warmKiB"] = rss(proc.pid)
            yield proc.pid, port, routes
            info["peakKiB"] = peak(proc.pid)
            if proc.poll() is not None:
                raise RuntimeError(f"{name} exited during trial")
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=2)
                except sp.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def trial(work, index):
    order = rotate(list(COMMANDS), index)
    run = {name: dict(samples=[]) for name in order}
    with ExitStack() as stack:
        servers = {name: stack.enter_context(server(work, name, run[name])) for name in order}
        for n in range(ROUNDS):
            for clients in rotate(CLIENTS, index + n):
                for route in rotate(["health", "json", "html", "template"], index + n):
                    for name in rotate(list(COMMANDS), index * ROUNDS + n):
                        pid, port, routes = servers[name]
                        if route in routes:
                            sample = batch(work, port, routes[route], clients, COUNT)
                            sample.update(rssKiB=rss(pid), route=route, clients=clients)
                            run[name]["samples"].append(sample)
    return run


def summarize(runs):
    if len(runs) != STARTS or any(r.keys() != COMMANDS.keys() for r in runs):
        raise ValueError("incomplete trial set")
    results = {}
    for name in COMMANDS:
        instances = [run[name] for run in runs]
        _, routes = cases(name)
        if any(len(i["samples"]) != ROUNDS * len(CLIENTS) * len(routes) or
               min(i["readyKiB"], i["warmKiB"], i["peakKiB"], i["readyNs"]) <= 0 for i in instances):
            raise ValueError(f"{name} incomplete trial")
        for clients in CLIENTS:
            for route in routes:
                trials = [[b for b in i["samples"] if (b["route"], b["clients"]) == (route, clients)]
                          for i in instances]
                rows = [b for series in trials for b in series]
                timings = sorted(ns for b in rows for ns in b["latencyNs"])
                if (any(len(t) != ROUNDS for t in trials) or any(len(b["latencyNs"]) != COUNT or
                        b["wallNs"] < max(b["latencyNs"]) or b["rssKiB"] <= 0 or b.get("errors") for b in rows)
                        or any(type(n) != int or n <= 0 for n in timings)):
                    raise ValueError(f"{name} invalid {route} batch")

                def rate(series):
                    return round(len(series) * COUNT * 1e9 / sum(b["wallNs"] for b in series))

                results.setdefault(f"{route}-{clients}", {})[name] = dict(
                    verified=len(timings), errors=0, rps=rate(rows), trialRps=[rate(t) for t in trials],
                    medianUs=median(timings) / 1000, p95Us=timings[math.ceil(len(timings) * .95)-1] / 1000,
                    p99Us=timings[math.ceil(len(timings) * .99)-1] / 1000,
                    rssKiB=median(b["rssKiB"] for b in rows), maxSampleKiB=max(b["rssKiB"] for b in rows),
                    readyKiB=median(i["readyKiB"] for i in instances),
                    peakKiB=median(i["peakKiB"] for i in instances),
                    readyMs=median(i["readyNs"] for i in instances) / 1e6)
    return results


def protocol():
    return dict(commands=COMMANDS, goBuild=GO_BUILD, sources=sources(), starts=STARTS,
                perBatch=COUNT, warmup=WARM, rounds=ROUNDS,
                probes={k: cases(k)[0] for k in ("go", "before-vm", "after-vm")})


def measure(args):
    spec = protocol()
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        artifacts = prepare(work, args)
        versions = [sp.check_output(cmd.split(), cwd=work, text=True).splitlines()[0] for cmd in
                    ("go version", "php -n -v", "./before/kscript --version", "./after/kscript --version")]
        cpu = next(line.split(":")[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                   if line.startswith("model name"))
        governor = Path("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
        meta = dict(platform=platform.platform(), python=platform.python_version(), versions=versions,
                    governor=governor.read_text().strip() if governor.is_file() else "unavailable",
                    memoryKiB=os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") // 1024,
                    cpu=cpu, cpus=os.cpu_count(), artifacts=artifacts, startUTC=time.strftime("%FT%TZ", time.gmtime()),
                    startLoad=os.getloadavg())
        runs = [trial(work, t) for t in range(STARTS)]
        meta.update(endUTC=time.strftime("%FT%TZ", time.gmtime()), endLoad=os.getloadavg())
    if spec != protocol():
        raise ValueError("benchmark changed during measurements")
    report = dict(meta=meta, protocol=spec, runs=runs, results=summarize(runs))
    with args.output.open("x") as output:
        json.dump(report, output, separators=(",", ":"))
        output.write("\n")
    return report


# e81bc82 used the original web starter command. Pin the complete archived
# comparisons so its runner fingerprint cannot be reused for new measurements.
# The only workload change since these reports is the response failure
# path. Keep checking the live source even for a byte-pinned old report.
MIGRATED_HANDLER = {
    "bytes": 2681,
    "sha256": "845ed80dcdc055e574a0ade3125d239a0c4a86ad406ac1f2fcf43cbd7f73df12",
}
ARCHIVED_REPORTS = {
    "d238500e629c8f46646aef264077e332b8ccd8c7cebadf1fa7e84b1cdb22ab3e",
    "02a4274e4e67993616a91b1a55859b70e9b7003643f232b8412d274e8361cd2c",
    "4e61d355eb1200310caaab7768ed8ff7c4efc55adb52b8a0cd5d25ea41aa460d",
    "8a6c758cb27b2c5e3266dbec20ac6bafbcf4c47e011e9b5cc5b75242641625ce",
}


def verify(report):
    expected = protocol()
    runner = report["protocol"]["sources"]["run.py"]
    if runner != expected["sources"]["run.py"]:
        content = json.dumps(report, sort_keys=True, separators=(",", ":")).encode()
        if sha256(content).hexdigest() not in ARCHIVED_REPORTS:
            raise ValueError("unrecognized report from a different benchmark runner")
        expected["sources"]["run.py"] = runner
        if expected["sources"]["issues.kscript"] == MIGRATED_HANDLER:
            expected["sources"]["issues.kscript"] = report["protocol"]["sources"]["issues.kscript"]
    if report["protocol"] != expected or report["results"] != summarize(report["runs"]):
        raise ValueError("source, protocol or result mismatch")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", nargs=2, metavar=("CLI", "CATALOGUE"), type=Path)
    parser.add_argument("--after", nargs=2, metavar=("CLI", "CATALOGUE"), type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--verify", type=Path, nargs="+")
    args = parser.parse_args()
    if args.verify:
        reports = [json.loads(path.read_text()) for path in args.verify]
        for report in reports:
            verify(report)
            if report["protocol"] != reports[0]["protocol"]:
                raise ValueError("different protocols in repetitions")
            if report["meta"]["artifacts"] != reports[0]["meta"]["artifacts"]:
                raise ValueError("different artifacts in repetitions")
    elif args.before and args.after and args.output and not args.output.exists():
        reports = [measure(args)]
    else:
        parser.error("supply --verify FILE or --before CLI CATALOGUE --after CLI CATALOGUE --output NEW_FILE")
    for report in reports:
        print(report["meta"]["startUTC"], "route-clients engine req/s median-us p95-us p99-us RSS-KiB")
        for case, engines in report["results"].items():
            for name, row in engines.items():
                print(case, name, row["rps"], row["medianUs"], row["p95Us"], row["p99Us"], row["rssKiB"])


if __name__ == "__main__":
    main()
