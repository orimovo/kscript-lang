"""Compare the framework extracts on the pinned C# runtime, VM and standalone."""
import argparse
from http.client import HTTPConnection
import json
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent
PACKAGES = {"ping": ("http", "routes", "middleware", "web", "query", "router"), "health": ("http", "web", "query", "router"),
            "markdown": ("markdown", "html")}
MARKDOWN = """<p>Nice post &lt;script&gt;steal()&lt;/script&gt;</p>
<p><strong>Bold</strong> and <a href="https://example.com/docs">docs</a></p>
"""


def run(cwd, *args):
    result = subprocess.run(args, cwd=cwd, capture_output=True, text=True, encoding="utf-8", timeout=90)
    if result.returncode or result.stderr:
        raise ValueError(f"{args[0]} failed for {cwd.name}: {result.stdout[:500]} {result.stderr[:500]}")
    return result.stdout


def request(server, port, method, path):
    deadline = time.monotonic() + 10
    while server.poll() is None:
        connection = HTTPConnection("127.0.0.1", port, timeout=5)
        try:
            connection.request(method, path, headers={"Connection": "close"})
            response = connection.getresponse()
            return response.status, response.read(), response.headers
        except ConnectionRefusedError:
            if time.monotonic() > deadline:
                raise TimeoutError(f"Server did not listen on port {port}")
            time.sleep(0.05)
        finally:
            connection.close()
    out, err = server.communicate(timeout=2)
    raise ValueError(f"Server exited: {out[:500]!r} {err[:500]!r}")


def serve(name, cwd, command, legacy=False):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    flags = (["serve", ".", "--host", "127.0.0.1", "--port", str(port), "--no-reload", "--no-jit"]
             if legacy else ["--serve", "--listen", f"127.0.0.1:{port}"])
    if not legacy and len(command) > 1:
        flags.append("--locked")
    with subprocess.Popen([*command, *flags], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as server:
        try:
            health = name == "health"
            path, payload = ("/api/health", b'{"ok":true}') if health else ("/ping", b"pong")
            for method, route, expected in [("GET", path, 200), ("HEAD", path, 200),
                                            ("GET", "/missing", 404), ("POST", path, 405)]:
                code, body, headers = request(server, port, method, route)
                if code != expected or (code == 200 and body != (payload if method == "GET" else b"")):
                    raise ValueError(f"{command[0]} {method} {route}: {code} {body[:100]!r}")
                if health and code == 200:
                    for key, value in [("X-Frame-Options", "DENY"), ("X-Content-Type-Options", "nosniff")]:
                        if headers.get(key) != value:
                            raise ValueError(f"{command[0]} {method} {route}: unexpected {key}")
                    if headers.get_content_type() != "application/json":
                        raise ValueError(f"{command[0]} {method} {route}: unexpected MIME type")
        finally:
            server.terminate()
            try:
                server.communicate(timeout=3)
            except subprocess.TimeoutExpired:
                server.kill()
                server.communicate(timeout=3)


def compare(name, work, legacy, cli, libraries):
    app = work / "native"
    original = work / "original"
    shutil.copytree(ROOT / name / "native", app)
    shutil.copytree(ROOT / name / "original", original)
    dependencies = {}
    packages = PACKAGES[name]
    if "routes" in packages and (libraries / "libraries/kscript-policy").is_dir():
        packages += ("policy",)
    for slug in packages:
        folder = "kscript-" + slug
        shutil.copytree(libraries / "libraries" / folder, app / folder)
        dependencies["kscript/" + slug] = {"path": folder}
        if slug == "routes":
            dependencies["kscript/routes"]["listen"] = True
    (app / "kscript.json").write_text(json.dumps({"schemaVersion": 1, "dependencies": dependencies}),
                                     encoding="utf-8")
    run(app, cli, "lock", "main.kscript")
    exe = work / "server"
    run(app, cli, "build", "main.kscript", "--out", exe, "--locked")
    if name == "markdown":
        for cwd, command in [(original, [legacy, "main.kscript"]), (app, [cli, "main.kscript", "--locked"]),
                             (work, [exe])]:
            if run(cwd, *command) != MARKDOWN:
                raise ValueError(f"Unexpected Markdown output from {command[0]}")
    else:
        serve(name, original, [legacy], legacy=True)
        serve(name, app, [cli, "run", "main.kscript"])
        serve(name, work, [exe])
    print(f"Matched {name} on C#, VM and standalone", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", required=True, type=Path)
    parser.add_argument("--reference", required=True, type=Path)
    parser.add_argument("--libraries", required=True, type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="kscript-framework-") as directory:
        for case in PACKAGES:
            compare(case, Path(directory) / case, args.reference.resolve(),
                    args.kscript.resolve(), args.libraries.resolve())
