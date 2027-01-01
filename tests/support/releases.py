"""Runs a command against stand-in release hosts, with the real curl.

The one argument is JSON: `command`, `folder` with the files to serve, `env` and
`downgrade`. The command gets this program as its proxy, on loopback, and a
certificate made for this run, so nothing leaves the machine. A file of
kscript-libraries is taken from `folder`/libraries when that is there, the
package.kspkg of a library from NAME-VERSION.kspkg if that is there, and
`timeout` gives a command more than a minute. `to` names the host that a
redirect goes to. With `redirect` false nothing is
redirected, for a command that takes no other host than GitHub's. Otherwise
every file is
first redirected: to another HTTPS host, as GitHub does, or with `downgrade` to
plain HTTP, where anyone on the way could answer. Prints how the command ended,
its output, and the paths asked for over each protocol.
"""
import json
import os
from pathlib import Path
import socket
import ssl
import subprocess
import sys
import tempfile
import threading

HOSTS = ["github.com", "raw.githubusercontent.com", "release-assets.githubusercontent.com", "files.example.test"]
plan = json.loads(sys.argv[1])
folder = Path(plan["folder"])
asked = {"https": [], "http": []}
# Where a redirect goes: an unknown host, unless the command takes only the real ones.
to = plan.get("to", HOSTS[-1])


def head(stream):
    data = b""
    while not data.endswith(b"\r\n\r\n"):
        byte = stream.recv(1)
        if not byte:
            return []
        data += byte
    lines = data.decode("latin-1").split("\r\n")
    host = next((line.split(":")[1].strip() for line in lines if line.lower().startswith("host:")), "")
    return [*lines[0].split(" "), host]


def reply(stream, status, body=b"", extra=""):
    stream.sendall(f"HTTP/1.1 {status}\r\nContent-Length: {len(body)}\r\n{extra}"
                   "Connection: close\r\n\r\n".encode() + body)


def serve(stream):
    try:
        request = head(stream)
        if not request:
            return
        method, target = request[:2]
        kind, first = "http", False
        if method == "CONNECT":
            # No "Connection: close" here: Windows PowerShell obeys it and drops the tunnel.
            stream.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            stream = secure.wrap_socket(stream, server_side=True)
            request = head(stream)
            if not request:
                return
            target, host = request[1], request[-1]
            kind, first = "https", host != to
        name = target.rsplit("/", 1)[-1]
        asked[kind].append(name)
        of = folder / "libraries" if "/kscript-libraries/" in target else folder
        of = of if of.is_dir() else folder
        # One package of many has the name that the bundle has for it.
        _, pkg, rest = target.partition("/kscript-libraries/releases/download/pkg/")
        if pkg and name == "package.kspkg":
            whose = "-".join(rest.split("/")[:2]) + ".kspkg"
            name = whose if (of / whose).is_file() else name
        if first and plan.get("redirect", True):
            scheme = "http" if plan["downgrade"] else "https"
            # The whole path, which says whose release the file is of.
            path = "/" + target.split("://", 1)[-1].split("/", 1)[-1].lstrip("/")
            reply(stream, "302 Found", extra=f"Location: {scheme}://{to}{path}\r\n")
        elif (of / name).is_file():
            reply(stream, "200 OK", (of / name).read_bytes())
        else:
            reply(stream, "404 Not Found")
    except OSError:
        pass  # The client left, as it may.
    finally:
        stream.close()


def accept(listener):
    while True:
        stream, _ = listener.accept()
        stream.settimeout(30)
        threading.Thread(target=serve, args=(stream,), daemon=True).start()


with tempfile.TemporaryDirectory() as work:
    work = Path(work)
    names = ",".join("DNS:" + host for host in HOSTS)
    (work / "request").write_text(
        "[req]\ndistinguished_name=name\nx509_extensions=ends\nprompt=no\n[name]\nCN=github.com\n"
        f"[ends]\nbasicConstraints=critical,CA:TRUE\nsubjectAltName={names}\n")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-sha256",
                    "-config", work / "request", "-keyout", work / "key", "-out", work / "certificate"],
                   check=True, capture_output=True)
    secure = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    secure.load_cert_chain(work / "certificate", work / "key")
    listener = socket.create_server(("127.0.0.1", 0))
    threading.Thread(target=accept, args=(listener,), daemon=True).start()
    proxy = f"http://127.0.0.1:{listener.getsockname()[1]}"
    env = {k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy")}
    env.update(https_proxy=proxy, http_proxy=proxy, CURL_CA_BUNDLE=str(work / "certificate"))
    env.update(plan["env"])
    done = subprocess.run(plan["command"], env=env, stdin=subprocess.DEVNULL, cwd=plan.get("cwd"), capture_output=True,
                          timeout=plan.get("timeout", 60))
print(json.dumps({"code": done.returncode, "output": (done.stdout + done.stderr).decode(errors="replace"), **asked}))
