"""Runs a command against stand-in release hosts, with the real curl or wget.

The one argument is JSON: `command`, `folder` with the files to serve, `env` and
`downgrade`, and `rc_proxy` to name the proxy in a start file of Wget2 too,
the "user" one or the "system" one. A
variable that `env` gives as null is taken away. The command gets this program as its proxy, on loopback, and a
certificate made for this run, so nothing leaves the machine. Every file is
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

HOSTS = ["github.com", "raw.githubusercontent.com", "files.example.test"]
plan = json.loads(sys.argv[1])
folder = Path(plan["folder"])
asked = {"https": [], "http": []}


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
            kind, first = "https", host != HOSTS[-1]
        name = target.rsplit("/", 1)[-1]
        asked[kind].append(name)
        if first:
            scheme = "http" if plan["downgrade"] else "https"
            reply(stream, "302 Found", extra=f"Location: {scheme}://{HOSTS[-1]}/{name}\r\n")
        elif (folder / name).is_file():
            reply(stream, "200 OK", (folder / name).read_bytes())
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
    trust = f"ca_certificate = {work / 'certificate'}\n"
    (work / "wgetrc").write_text(trust)
    (work / "proxied").write_text(f"{trust}https_proxy = {proxy}\n")
    env = {k: v for k, v in os.environ.items() if not k.lower().endswith("_proxy")}
    env.update(https_proxy=proxy, http_proxy=proxy, CURL_CA_BUNDLE=str(work / "certificate"),
               WGETRC=str(work / "wgetrc"), WGET2RC=str(work / "wgetrc"))
    env["KSCRIPT_TEST_PROXY"] = proxy
    if start_file := plan.get("rc_proxy"):
        env[{"user": "WGET2RC", "system": "SYSTEM_WGET2RC"}[start_file]] = str(work / "proxied")
    env.update(plan["env"])
    env = {k: v for k, v in env.items() if v is not None}
    done = subprocess.run(plan["command"], env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=60)
print(json.dumps({"code": done.returncode, "output": (done.stdout + done.stderr).decode(errors="replace"), **asked}))
