#!/usr/bin/env python3
"""Runs built applications in a small container and fails when their memory
grows or runs out (docs/security.md, "Memory budget").

    python3 -B tools/soak.py project DIR      write the application, to build
    python3 -B tools/soak.py run APP          run that build as it is deployed
    python3 -B tools/soak.py check KSCRIPT    build it every way and run each
    ... check KSCRIPT --only fast:128         one of them, as CI does on a runner each

The container has the built file and nothing else to run, and no --memory: the
application finds its limit itself. Needs Docker and a build for Linux."""
import argparse
import base64
import http.client
import json
import os
import re
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "tests/fixtures/memory"
BLOB = "/etc/soak-blob"
# ubuntu:24.04, for x86-64 and ARM. Another image is a change to review.
IMAGE = "ubuntu@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09"
# Takes more than any budget. Each must fail alone.
HOARDS = ["lists", "bytes", "captures", "hidden", "parsed", "nested", "recursion", "gaps"]
# What a small request may take: a wait for a worker and then a run, five
# seconds each, beside everything else. With nothing beside it, far less.
BUSY, CALM = 10, 1
PAUSES = 2
UPGRADE = ("GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
           "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: "
           + base64.b64encode(bytes(16)).decode() + "\r\n\r\n").encode()


def docker(*args, check=True):
    done = subprocess.run(["docker", *args], capture_output=True, text=True)
    if check and done.returncode:
        raise SystemExit(f"docker {args[0]}: {done.stderr.strip()}")
    return done.stdout.strip()


def project(folder):
    shutil.copytree(FIXTURE, folder, dirs_exist_ok=True)
    main = folder / "main.kscript"
    main.write_text(main.read_text().replace("BLOB", BLOB))
    (folder / "blob").write_text("x" * 900_000)


class Service:
    def __init__(self, app, args):
        blob = app.parent / "blob"
        # Docker would make a folder of what is missing.
        for file in (app, blob):
            if not file.is_file():
                raise SystemExit(f"not a file: {file}")
        self.name = f"kscript-soak-{os.getpid()}"
        self.memory = args.memory
        self.container = [
            "--name", self.name, "--memory", f"{args.memory}m", "--memory-swap", f"{args.memory}m",
            "--volume", f"{app}:/app:ro", "--volume", f"{blob}:{BLOB}:ro",
            # The VM needs the source as well.
            *(["--volume", f"{app.parent}:/site:ro"] if args.program else []), args.image,
            "/app", *args.program]
        try:
            self.refuse_all_of_it()
            docker("run", "-d", "--publish", "127.0.0.1::8080", *self.container,
                   "--serve", "--listen-public", "0.0.0.0:8080",
                   # Docker gives every client one address.
                   "--socket-per-ip", "128",
                   "--workers", str(args.workers), "--exec", "/usr/bin/cat")
            address = docker("port", self.name, "8080", check=False)
            if not address:
                raise SystemExit("the application stopped:\n" + self.log())
            self.address = ("127.0.0.1", int(address.splitlines()[0].rsplit(":", 1)[1]))
            # What forwards the port reads on for a client that reads nothing.
            # Only on Linux is there a way past it.
            inside = docker("inspect", "--format",
                            "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}", self.name)
            if sys.platform == "linux" and inside:
                self.address = (inside, 8080)
            for _ in range(50):
                if self.ask("small/1", 2):
                    return
                time.sleep(0.2)
            raise SystemExit("the application does not answer:\n" + self.log())
        except BaseException:
            self.close()
            raise

    def refuse_all_of_it(self):
        """A budget of the container's whole limit leaves nothing for the program
        file and the stacks, so the system would end the process instead."""
        try:
            # The first of a runner also fetches the image.
            done = subprocess.run(["docker", "run", *self.container, "--memory", f"{self.memory}MB"],
                                  capture_output=True, text=True, timeout=300)
            said = done.stdout + done.stderr
        except subprocess.TimeoutExpired:
            said = "still running"
        self.close()
        if "KS_MEMORY_BUDGET" not in said:
            raise SystemExit(f"a budget of the whole container was accepted:\n{said}")

    def close(self):
        docker("rm", "-f", self.name, check=False)

    def log(self):
        done = subprocess.run(["docker", "logs", "--tail", "20", self.name],
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        return done.stdout

    def ask(self, path, timeout=20):
        """Whether the request was answered."""
        client = http.client.HTTPConnection(*self.address, timeout=timeout)
        try:
            client.request("GET", "/" + path)
            answer = client.getresponse()
            return answer.status == 200 and answer.read().startswith(b"done")
        except (OSError, http.client.HTTPException):
            return False
        finally:
            client.close()

    def push(self):
        """A WebSocket that is sent 200 KB and answers with 100 KB."""
        try:
            with socket.create_connection(self.address, timeout=20) as client:
                client.sendall(UPGRADE)
                got = 0
                while got < 200_000:
                    part = client.recv(65536)
                    if not part:
                        return False
                    got += len(part)
                client.sendall(b"\x81\xff" + struct.pack(">Q", 100_000) + bytes(4) + b"x" * 100_000)
                client.sendall(b"\x88\x82" + bytes(4) + b"\x03\xe8")
                return True
        except OSError:
            return False

    def slow(self, kind, done):
        """A client that leaves 900 KB unfinished until `done`: a request body or
        a message it does not complete, or a reply it does not read."""
        try:
            with socket.socket() as client:
                client.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
                client.settimeout(1)
                client.connect(self.address)
                if kind == "body":
                    client.sendall(b"POST /small/1 HTTP/1.1\r\nHost: x\r\n"
                                   b"Content-Length: 900001\r\n\r\n" + b"x" * 900_000)
                elif kind == "message":
                    client.sendall(UPGRADE + b"\x81\xff" + struct.pack(">Q", 900_001)
                                   + bytes(4) + b"x" * 900_000)
                else:
                    client.sendall(b"GET /page/1 HTTP/1.1\r\nHost: x\r\n\r\n")
                done.wait()
        except OSError:
            pass

    def resident(self):
        status = docker("exec", self.name, "cat", "/proc/1/status", check=False)
        found = re.search(r"VmRSS:\s+(\d+) kB", status)
        return int(found[1]) / 1024 if found else None

    def killed(self):
        state = json.loads(docker("inspect", "--format", "{{json .State}}", self.name))
        events = docker("exec", self.name, "cat", "/sys/fs/cgroup/memory.events", check=False)
        kills = re.search(r"oom_kill (\d+)", events)
        return not state["Running"] or state["OOMKilled"] or bool(kills and int(kills[1]))

    def peak(self):
        peak = docker("exec", self.name, "cat", "/sys/fs/cgroup/memory.peak", check=False)
        return int(peak) / 2**20 if peak.isdigit() else None


def rising(samples, limit):
    """Whether memory at rest still grows after the first third of the rounds:
    the later half of what remains lies more than a sixth of the limit above
    the earlier one. The allocator may keep an eighth between requests."""
    settled = samples[len(samples) // 3:]
    half = len(settled) // 2
    if half < 2:
        return False
    return statistics.median(settled[half:]) - statistics.median(settled[:half]) > limit / 6


def together(jobs):
    threads = [threading.Thread(target=job) for job in jobs]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()


def slow_after(rounds):
    """Whether small requests are still slow once it is over. A shared runner can
    stop the whole container for a second, which holds up a request or two now
    and then. A service holds up more of them, or some in many rounds."""
    late = [sum(took > CALM for took in times) for times in rounds]
    return (any(count > PAUSES for count in late)
            or sum(count > 0 for count in late) > max(1, len(late) // 4)
            or any(took > BUSY for times in rounds for took in times))


def soak(service, rounds):
    lost, wrong, samples = {}, {}, []
    busy, calm = [], []

    def expect(kind, answered):
        if not answered:
            lost[kind] = lost.get(kind, 0) + 1

    def small(i, times):
        started = time.monotonic()
        answered = service.ask(f"small/{i}")
        times.append(time.monotonic() - started)
        expect("small", answered)

    def plain(number):
        for i in range(25):
            small(i, busy)
        expect("slot", service.ask(f"slot/{number % 8}"))
        expect("file", service.ask("file/0"))
        expect("push", service.push())

    def greedy(kind):
        # Gaps between small blocks take what the count alone does not show.
        size = service.memory * 75 // 128 if kind == "gaps" else 9000
        if service.ask(f"{kind}/{size}"):
            wrong[kind] = wrong.get(kind, 0) + 1

    for number in range(rounds):
        jobs = [lambda n=number * 4 + i: plain(n) for i in range(4)]
        # Four at once asked for 80 MB each when this killed the process.
        jobs += [lambda i=i: greedy(HOARDS[(number + i) % len(HOARDS)]) for i in range(4)]
        # Three times the smallest container, held through the whole round.
        done = threading.Event()
        kinds = ["body", "message", "reply"] * 32
        slow = [threading.Thread(target=service.slow, args=(kind, done)) for kind in kinds]
        for thread in slow:
            thread.start()
        together(jobs)
        done.set()
        for thread in slow:
            thread.join()
        # Whoever left with a message unfinished is noticed after a second.
        time.sleep(1.5)
        # It is as quick as before.
        after = []
        for i in range(25):
            small(i, after)
        calm.append(after)
        # Many small blocks, on each worker in turn, well inside its part.
        for _ in range(4):
            expect("rows", service.ask(f"rows/{service.memory * 20 // 128}"))
        # Written six times as long: refused, but not after building it all.
        service.ask("control/0")
        time.sleep(0.1)
        if service.killed():
            break
        samples.append(service.resident())
    failures = []
    if service.killed():
        failures.append("out of memory")
    elif rising(samples, service.memory):
        failures.append("memory grows")
    if lost:
        failures.append("requests inside their part failed")
    if wrong:
        failures.append("requests past the budget were answered")
    slowest = {"busy": round(max(busy), 2), "calm": round(max(map(max, calm), default=0), 2)}
    if slowest["busy"] > BUSY:
        failures.append("small requests waited too long")
    if slow_after(calm):
        failures.append("small requests are still slow afterwards")
    shown = [round(x, 1) for x in samples[:: max(1, len(samples) // 10)]]
    return {"memory": service.memory, "rounds": len(samples), "restingMb": shown,
            "peakMb": service.peak() and round(service.peak(), 1),
            "slowestSmall": slowest, "lost": lost, "wrong": wrong, "failures": failures}


# A container this small has no room for a mistake. The larger one has room for
# memory that grows slowly, which shows after more rounds.
CHECKS = [("native", 28, 12), ("fast", 28, 12), ("static", 28, 12), ("fast", 128, 24),
          ("static", 128, 24), ("vm", 128, 12)]
STATIC = "x86_64-unknown-linux-musl"


def name(kind, memory):
    return f"{kind}:{memory}"


def chosen(kinds, only):
    """The checks to run. Fails for a name that is none of them and when
    nothing is left: a run that checks nothing must not pass."""
    known = [name(kind, memory) for kind, memory, _ in CHECKS]
    unknown = [one for one in only or [] if one not in known]
    if unknown:
        raise SystemExit(f"no such check: {', '.join(unknown)} (there are {', '.join(known)})")
    checks = [(kind, memory, rounds) for kind, memory, rounds in CHECKS
              if kind in kinds and (not only or name(kind, memory) in only)]
    if not checks:
        raise SystemExit("no check chosen")
    return checks


def check(args):
    kinds = {"native": ["--native"], "fast": ["--fast"], "static": ["--fast", "--target", STATIC]}
    checks = chosen(args.kinds, args.only)
    built = {kind for kind, _, _ in checks}
    failed = False
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder).resolve()
        project(folder)
        shutil.copy(args.kscript, folder / "vm")

        def kscript(*command):
            subprocess.run([folder / "vm", *command], cwd=folder, check=True)

        kscript("lock", "main.kscript")
        for kind, flags in kinds.items():
            if kind in built:
                kscript("build", "main.kscript", "--out", kind, *flags)
        for kind, memory, rounds in checks:
            program = ["run", "/site/main.kscript"] if kind == "vm" else []
            print(f"{kind}, {memory} MB", flush=True)
            failed |= start(argparse.Namespace(
                app=folder / kind, program=program, memory=memory, workers=args.workers,
                rounds=rounds, image=args.image))
    return failed


def start(args):
    """Whether the application failed."""
    service = Service(args.app.resolve(), args)
    try:
        result = soak(service, args.rounds)
        print(json.dumps(result), flush=True)
        if result["failures"]:
            print(service.log(), file=sys.stderr)
        return bool(result["failures"])
    finally:
        service.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("project").add_argument("folder", type=Path)
    run = commands.add_parser("run")
    run.add_argument("app", type=Path)
    run.add_argument("program", nargs="*", help="arguments before --serve, for the VM")
    run.add_argument("--memory", type=int, default=128, help="the container's limit in MB")
    run.add_argument("--rounds", type=int, default=30)
    every = commands.add_parser("check")
    every.add_argument("kscript", type=Path)
    every.add_argument("--kinds", default="native,fast,static,vm", type=lambda s: s.split(","))
    every.add_argument("--only", action="append", metavar="KIND:MB",
                       help="only this check, such as fast:128; may be repeated")
    for command in (run, every):
        command.add_argument("--workers", type=int, default=4)
        # No older than the system that builds: the application may need its libc.
        command.add_argument("--image", default=IMAGE)
    args = parser.parse_args()
    if args.command == "project":
        return project(args.folder)
    return check(args) if args.command == "check" else start(args)


if __name__ == "__main__":
    sys.exit(main())
