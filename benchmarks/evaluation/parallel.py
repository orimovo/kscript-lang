"""Time four Redis reads in order and in one `parallel` block (plan step 11).

A loopback fake answers each read after a fixed delay, so the result shows what
the block saves on waiting, not what a real server or network does. Needs a
build with host features.
"""
import argparse
import json
import os
from pathlib import Path
import socket
import socketserver
import statistics
import subprocess as sp
import sys
import tempfile
import threading
import time

DELAYS_MS = (0, 5, 20)
LIBRARY = 'export fn ask(args: list<string>): string => hostRedisRead(args)\n'
CALLS = [f'lib.ask(["GET", "key{n}"])' for n in range(4)]
CHECK = " and ".join(f'{name}->contains("Ann")' for name in "abcd")
PROGRAMS = {
    "order": "".join(f"let {name} = {call}\n" for name, call in zip("abcd", CALLS)) + f"echo {CHECK}\n",
    "block": "let r = parallel {\n" + ",\n".join(f"{n}: {c}" for n, c in zip("abcd", CALLS))
             + "\n}\necho " + " and ".join(f'r.{n}->contains("Ann")' for n in "abcd") + "\n",
}


class Fake(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True
    delay = 0.0


class Reply(socketserver.BaseRequestHandler):
    def handle(self):
        sent = b""
        while chunk := self.request.recv(4096):
            sent += chunk
        if sent:
            time.sleep(self.server.delay)
            self.request.sendall(b"$3\r\nAnn\r\n+OK\r\n")
            self.request.shutdown(socket.SHUT_WR)


def project(root, cli):
    """One directory per program, because a lock belongs to one entry."""
    commands = {}
    for name, body in PROGRAMS.items():
        folder = root / name
        (folder / "lib").mkdir(parents=True)
        (folder / "lib/kscript.json").write_text(json.dumps(
            {"schemaVersion": 1, "name": "acme/lib", "kind": "library", "version": "1.0.0",
             "exports": {".": "index.kscript"}, "capabilities": [], "dependencies": {}}), encoding="utf-8")
        (folder / "lib/index.kscript").write_text(LIBRARY, encoding="utf-8")
        (folder / "kscript.json").write_text(json.dumps(
            {"schemaVersion": 1, "dependencies": {"acme/lib": {"path": "lib", "host": ["connect"]}}}),
            encoding="utf-8")
        (folder / "main.kscript").write_text('import "acme/lib" as lib\n' + body, encoding="utf-8")
        output = folder / "app"
        for command in (["lock", "main.kscript"], ["build", "main.kscript", "--out", output, "--locked"]):
            sp.run([cli, *command], cwd=folder, check=True, capture_output=True, timeout=600)
        commands["vm", name] = (folder, [cli, "run", "main.kscript"])
        commands["standalone", name] = (folder, [output])
    return commands


def measure(target, address, mode):
    folder, command = target
    start = time.perf_counter_ns()
    result = sp.run([*command, "--connect", address, *(["--locked"] if mode == "vm" else [])], cwd=folder, capture_output=True, timeout=60, check=True)
    elapsed = time.perf_counter_ns() - start
    out = json.loads(result.stdout)["result"]["output"] if mode == "vm" else result.stdout.decode()
    if out.strip() != "true":
        raise ValueError(f"{command} printed {out!r}")
    return elapsed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, required=True, help="release with host features")
    parser.add_argument("--samples", type=int, default=15)
    parser.add_argument("--output", type=Path, required=True, help="new JSON file")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("--output must be a new file")
    cli = args.kscript.resolve(strict=True)
    report = {"samples": args.samples, "reads": len(CALLS), "startLoad": os.getloadavg(), "rows": []}
    with tempfile.TemporaryDirectory(prefix="kscript-eval-") as directory, Fake(("127.0.0.1", 0), Reply) as server:
        root = Path(directory).resolve()
        commands = project(root, cli)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        address = "127.0.0.1:%d" % server.server_address[1]
        try:
            for delay in DELAYS_MS:
                server.delay = delay / 1000
                timings = {key: [] for key in commands}
                for number in range(-1, args.samples):
                    keys = list(commands)
                    for key in keys[number % len(keys):] + keys[:number % len(keys)]:
                        elapsed = measure(commands[key], address, key[0])
                        if number >= 0:
                            timings[key].append(elapsed)
                for (mode, program), data in timings.items():
                    report["rows"].append({"delayMs": delay, "mode": mode, "program": program,
                                           "medianMs": statistics.median(data) / 1e6,
                                           "minMs": min(data) / 1e6, "maxMs": max(data) / 1e6,
                                           "rawNs": data})
        finally:
            server.shutdown()
    report["endLoad"] = os.getloadavg()
    args.output.write_text(json.dumps(report, separators=(",", ":")) + "\n", encoding="utf-8")
    for row in report["rows"]:
        print({k: v for k, v in row.items() if k != "rawNs"})


if __name__ == "__main__":
    sys.exit(main())
