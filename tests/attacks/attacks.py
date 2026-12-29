"""Run hostile traffic against a real KScript application, on loopback only.

    python3 -B tests/attacks/attacks.py KSCRIPT --catalog target/kscript-libraries-v1.json

The main target is what a user deploys: the file `kscript build` writes, started
in a folder that holds only that file and `public/`. The VM (`kscript serve`)
and the optimised build (`--native`) run the same cases for comparison.

Every case checks a status or a code, never a message, and then that the same
process still serves. `--service PROVIDER` adds the database and sign-in cases.
`--production CLI` checks that the minimal CLI does not serve the application.
"""
import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import select
import shutil
import socket
import sqlite3
import string
import struct
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import quote, unquote, urlencode
import uuid

APP = Path(__file__).resolve().parent / "app"
SUFFIX = ".exe" if os.name == "nt" else ""
HOST = "site.example.test"
ORIGIN = "https://" + HOST
FORM = "application/x-www-form-urlencoded"
LIBRARIES = "auth html http json middleware orm policy query router routes service socket sql view web".split()
LISTEN, SERVICE = {"routes", "socket"}, {"auth", "orm", "sql"}
# In every file that must not be served. Random, so a reply holds it only by reading one.
MARKER = uuid.uuid4().hex
# The request deadline of the host, and what a busy CI machine may add to it.
DEADLINE, SLACK = 5, 4
# More than the system buffers for one connection.
BIG = 12 << 20


# Building ------------------------------------------------------------------

def command(args, cwd, code=None):
    done = subprocess.run([str(a) for a in args], cwd=cwd, capture_output=True, timeout=600)
    text = (done.stdout + done.stderr).decode(errors="replace")
    if code is None:
        assert done.returncode == 0, text
    else:
        assert done.returncode != 0 and re.search(rf"\b{code}\b", text), (code, text)


def project(catalog, folder):
    """The application with its libraries copied from the catalogue."""
    shutil.copytree(APP, folder)
    files = json.loads(Path(catalog).read_text(encoding="utf-8"))["files"]
    dependencies, waiting = {}, list(LIBRARIES)
    for name in waiting:
        package = "kscript-" + name
        # Some releases of a library need one more.
        needed = json.loads(files[package + "/kscript.json"])["dependencies"]
        waiting += [other for other in (key.partition("/")[2] for key in needed) if other not in waiting]
        for key in [k for k in files if k.startswith(package + "/")]:
            target = folder / key
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(files[key], encoding="utf-8", newline="")
        dependencies["kscript/" + name] = {
            "path": package, **({"listen": True} if name in LISTEN else {}),
            **({"service": True} if name in SERVICE else {})}
    manifest = {"schemaVersion": 1, "main": "main.kscript", "http": {"origin": ORIGIN}, "dependencies": dependencies}
    (folder / "kscript.json").write_text(json.dumps(manifest), encoding="utf-8")
    public = folder / "public"
    public.mkdir()
    (public / "app.css").write_text("body{}", encoding="utf-8")
    (public / "big.css").write_bytes(b"\0" * BIG)
    (public / ".env").write_text(MARKER, encoding="utf-8")
    (folder / "secret.txt").write_text(MARKER, encoding="utf-8")
    return folder


def links(folder):
    """Ways out of `public/`. A copy would turn the hard link into a file."""
    if os.name != "nt":
        (folder / "public/link.txt").symlink_to("../secret.txt")
        (folder / "public/up").symlink_to("..")
        os.link(folder / "secret.txt", folder / "public/hard.txt")


class Target:
    """One way to run the application."""

    def __init__(self, name, cli, flags=None):
        self.name, self.cli, self.flags = name, cli, flags

    def prepare(self, source, entry, work):
        """The command and the folder to start it in."""
        folder = work / f"{self.name}-{entry}"
        shutil.copytree(source, folder)
        command([self.cli, "lock", entry + ".kscript"], folder)
        if self.flags is None:
            links(folder)
            return [self.cli, "serve", entry + ".kscript", "--port", "0"], folder, ["--locked"]
        exe = folder / (entry + SUFFIX)
        command([self.cli, "build", entry + ".kscript", "--out", exe, *self.flags, "--locked"], folder)
        deployed = work / f"{self.name}-{entry}-deployed"
        deployed.mkdir()
        shutil.copy2(exe, deployed / exe.name)
        shutil.copytree(source / "public", deployed / "public")
        shutil.copy2(source / "secret.txt", deployed / "secret.txt")
        links(deployed)
        return [deployed / exe.name, "--listen", "127.0.0.1:0", "--serve"], deployed, []


# Client --------------------------------------------------------------------

class Reply:
    def __init__(self, data):
        head, _, self.body = data.partition(b"\r\n\r\n")
        lines = head.decode("latin-1").split("\r\n")
        self.status = int(lines[0].split(" ")[1]) if data else None
        self.fields = [tuple(line.split(": ", 1)) for line in lines[1:]]
        self.replies = len(re.findall(rb"HTTP/1\.1 \d", data))

    def all(self, name):
        return [v for k, v in self.fields if k.lower() == name]


class Site:
    def __init__(self, process, port, log):
        self.process, self.port, self.log = process, port, log

    def connect(self, timeout=30):
        return socket.create_connection(("127.0.0.1", self.port), timeout=timeout)

    def raw(self, data, timeout=30):
        """Sends bytes as they are and reads until the server closes."""
        out = b""
        with self.connect(timeout) as stream:
            try:
                stream.sendall(data)
            except (ConnectionError, socket.timeout):
                pass  # Refused early. The reply can still be waiting.
            try:
                while chunk := stream.recv(65536):
                    out += chunk
            except ConnectionError:
                pass
        return Reply(out)

    # These read until the server closes, so they ask it to close. Without that a
    # kept connection adds its idle wait to every timing limit here.
    def get(self, path, **headers):
        return self.raw(request(path, **{"Connection": "close", **headers}))

    def post(self, path, body, kind="application/json", **headers):
        return self.raw(request(path, "POST", body, **{"Connection": "close", "Content-Type": kind, **headers}))

    def serving(self, within=DEADLINE + SLACK):
        """The same process answers a plain request, soon."""
        started = time.monotonic()
        last = None
        while time.monotonic() - started < within:
            assert self.process.poll() is None, "the server process ended"
            last = self.get("/").status
            if last == 200:
                return time.monotonic() - started
            time.sleep(0.05)
        raise AssertionError(f"not serving after {within} s: {last}")

    def memory(self):
        """Resident memory in MB, or None where `ps` is missing."""
        if os.name == "nt":
            return None
        return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(self.process.pid)])) // 1024


def request(path, method="GET", body=b"", **headers):
    lines = [f"{method} {path} HTTP/1.1", "Host: " + headers.pop("Host", HOST)]
    lines += [f"{k}: {v}" for k, v in headers.items()]
    if body or method == "POST":
        lines.append(f"Content-Length: {len(body)}")
    return ("\r\n".join(lines) + "\r\n\r\n").encode() + body


@contextmanager
def running(launch, *flags, log="server.log"):
    program, folder, last = launch
    log = folder / log
    env = {k: v for k, v in os.environ.items() if not k.startswith("KSCRIPT_")}
    with open(log, "wb") as out:
        process = subprocess.Popen([str(a) for a in [*program, *flags, *last]], cwd=folder, env=env,
                                   stdout=subprocess.DEVNULL, stderr=out)
    try:
        until = time.monotonic() + 30
        while not (match := re.search(rb"LISTENING 127\.0\.0\.1:(\d+)", log.read_bytes())):
            assert process.poll() is None and time.monotonic() < until, log.read_bytes()
            time.sleep(0.02)
        yield Site(process, int(match[1]), log)
    finally:
        process.kill()
        process.wait()


# Cases ---------------------------------------------------------------------

CASES = []


def case(*entries, flags=(), known=None, posix=False):
    """`known` marks a case that is expected to fail for now, with the reason."""
    def add(run):
        CASES.append((run, entries or ("main", "plain"), tuple(flags), known, posix))
        return run
    return add


@case()
def malformed_framing_is_refused(site):
    head = b"POST /count HTTP/1.1\r\nHost: a\r\n"
    for data, status in [
        (head + b"Content-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\nContent-Length: 4\r\n\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked, chunked\r\n\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\n\r\n2;a=b\r\n{}\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\nX-Trailer: 1\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\n\r\n2\n{}\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\n\r\n1\r\n{}\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\n\r\n0\r\n\r\nGET /items/2 HTTP/1.1\r\nHost: a\r\n\r\n", 400),
        (head + b"Transfer-Encoding: chunked\r\n\r\nfffffff\r\n", 413),
        (head + b"Transfer-Encoding: identity\r\n\r\n", 400),
        (head + b"Transfer-Encoding : chunked\r\n\r\n0\r\n\r\n", 400),
        (head + b"Transfer-Encoding:\tchunked\r\n\r\n0\r\n\r\n", 400),
        (head + b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}", 400),
        (head + b"Content-Length: 2\r\nContent-Length: 9\r\n\r\n{}", 400),
        (head + b"Content-Length: 2, 2\r\n\r\n{}", 400),
        (head + b"Content-Length: +2\r\n\r\n{}", 400),
        (head + b"Content-Length: -2\r\n\r\n{}", 400),
        (head + b"Content-Length: 0x2\r\n\r\n{}", 400),
        (head + b"Content-Length: 2 2\r\n\r\n{}", 400),
        (head + b"Content-Length: \r\n\r\n{}", 400),
        (head + b"Content-Length: 99999999999999999999\r\n\r\n{}", 413),
        (head + b"Expect: 100-continues\r\nContent-Length: 2\r\n\r\n", 417),
        (b"GET / HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\n{}", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nX: a\nTransfer-Encoding: chunked\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nX: a\rY: b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nX: a\0b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nX: a\r\n b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a/b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: user@a\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nX: b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nnocolon\r\n\r\n", 400),
        (b"GET http://a.test/ HTTP/1.1\r\nHost: a\r\n\r\n", 400),
        (b"GET  / HTTP/1.1\r\nHost: a\r\n\r\n", 400),
        (b"GET / HTTP/1.0\r\nHost: a\r\n\r\n", 400),
        (b"GET / HTTP/1.1 \r\nHost: a\r\n\r\n", 400),
        (b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n", 400),
        (b"BREW / HTTP/1.1\r\nHost: a\r\n\r\n", 405),
    ]:
        reply = site.raw(data)
        assert reply.status == status and reply.replies == 1, (data[:90], reply.status, status)


@case()
def bytes_after_a_request_are_never_a_second_one(site):
    second = b"GET /items/2 HTTP/1.1\r\nHost: a\r\n\r\n"
    for first, body in [(b"GET /items/1 HTTP/1.1\r\nHost: a\r\n\r\n", b"item 1"),
                        (b"POST /count HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\n{}", b"map"),
                        (b"POST /count HTTP/1.1\r\nHost: a\r\nContent-Length: 0\r\n\r\n", None)]:
        reply = site.raw(first + second)
        assert reply.replies == 1 and reply.all("connection") == ["close"], first
        assert reply.status == (400 if body is None else 200) and body in (None, reply.body), first


@case()
def oversized_input_is_refused(site):
    many = b"".join(b"X%d: a\r\n" % i for i in range(5000))
    head = b"GET / HTTP/1.1\r\nHost: a\r\n"
    for data, statuses in [
        (head + many + b"\r\n", [431]),
        (head + b"X: " + b"a" * 9000 + b"\r\n\r\n", [431]),
        (b"GET /" + b"a" * 9000 + b" HTTP/1.1\r\nHost: a\r\n\r\n", [414]),
        (b"POST /count HTTP/1.1\r\nHost: a\r\nContent-Length: 920000\r\n\r\n" + b"a" * 920_000, [413]),
        # A head that never ends. The plain listener closes without a reply.
        (head + b"X: " + b"a" * 2_000_000, [431, None]),
        (b"\0" * 200_000, [431, 400, None]),
        (b"\x16\x03\x01\x02\0\x01\0\x01\xfc\x03\x03\r\n\r\n", [400, None]),
    ]:
        reply = site.raw(data)
        assert reply.status in statuses, (data[:40], reply.status)
    assert site.raw(head + b"".join(b"X%d: a\r\n" % i for i in range(90)) + b"\r\n").status == 200


@case()
def hostile_json_is_bounded(site):
    started = time.monotonic()
    keys = json.dumps({f"k{i}": i for i in range(9999)}).encode()
    for body, status in [
        (b"[" * 200_000, 400), (b"[" * 200_000 + b"]" * 200_000, 400), (b'{"a":' * 90_000, 400),
        (keys, 200), (json.dumps({f"k{i}": 1 for i in range(30_000)}).encode(), 400),
        (b"[" + b",".join([b"[" + b",".join([b"1"] * 100) + b"]"] * 2000) + b"]", 400),
        (b"1" * 500_000, 400), (b"1e999999999", 400), (b"-", 400), (b"NaN", 400), (b'"\\ud800"', 400),
        (b'{"a":1,"a":2}', 400), (b'"' + b"\\u0000" * 80_000 + b'"', 200), (b"\xff\xfe", 400), (b"", 400),
        # A compressed body is data like any other. Nothing expands it.
        (b"\x1f\x8b\x08" + b"\0" * 50, 400),
    ]:
        reply = site.post("/count", body, **{"Content-Encoding": "gzip"} if body[:1] == b"\x1f" else {})
        assert reply.status == status, (body[:30], reply.status, status)
    # No single body took the time a request may use.
    assert time.monotonic() - started < DEADLINE + SLACK


@case()
def typed_input_takes_declared_fields_only(site):
    note = {"title": "a", "tags": []}
    reply = site.post("/notes", json.dumps(dict(note, admin=True, __proto__=1)).encode())
    assert reply.status == 200 and json.loads(reply.body) == note
    for body, status in [(b'{"title":"a","title":"b","tags":[]}', 400), (b"[]", 422), (b"{}", 422),
                         (json.dumps(dict(note, title={"$ne": 1})).encode(), 422),
                         (json.dumps(dict(note, title="a" * 201)).encode(), 422),
                         (json.dumps(dict(note, tags=[1])).encode(), 422)]:
        assert site.post("/notes", body).status == status, body
    assert site.post("/notes", json.dumps(note).encode(), "text/plain").status in (415, 422)
    for path in ["/items/99999999999999999999", "/items/-", "/items/1e3", "/items/%00", "/items/1%2F2"]:
        assert site.get(path).status in (400, 404), path


@case()
def a_nested_pattern_takes_linear_time(site):
    started = time.monotonic()
    assert site.get("/code?value=aaa").status == 200
    for value in ["a" * 4000 + "b", "a" * 30 + "!", "ab" * 2000]:
        assert site.get("/code?value=" + value).status == 422
    assert time.monotonic() - started < 2


@case()
def runaway_handlers_end_alone(site):
    for path in ["/spin", "/deep", "/spin"]:
        # The code is in the log, not in the reply.
        assert site.get(path).status == 500, path
        assert site.get("/items/3").body == b"item 3"
    codes = set(re.findall(r"KS_[A-Z_]+", site.log.read_text(errors="replace")))
    assert {"KS_STEP_LIMIT", "KS_RESOURCE_LIMIT"} <= codes, codes


@case()
def files_outside_the_public_folder_are_not_served(site):
    assert site.get("/static/app.css").status == 200
    for path in ["../secret.txt", "..%2fsecret.txt", "%2e%2e/secret.txt", "%252e%252e/secret.txt", "..\\secret.txt",
                 "..%5csecret.txt", "./app.css", "/app.css", "//secret.txt", "app.css/../../secret.txt", ".env",
                 "%2eenv", "app.css%00.txt", "app.css.", "app.css%20", "app.css::$data", "c:/secret.txt", "con",
                 "link.txt", "hard.txt", "up/secret.txt", "up/up/secret.txt", "", "app.css/", "main.kscript",
                 "../server.log", "a" * 5000]:
        reply = site.get("/static/" + path)
        assert reply.status in (400, 404, 414), (path, reply.status)
        assert MARKER.encode() not in reply.body, path
    assert site.post("/static/app.css", b"{}").status == 405


@case()
def request_text_cannot_add_a_header(site):
    good = site.get("/cookie?value=dark")
    flags = good.all("set-cookie")[0].split("; ")
    assert {"Secure", "HttpOnly", "SameSite=Strict", "Path=/"} <= set(flags) and flags[0] == "theme=dark"

    # Other text goes out percent-encoded: one value, and the same flags. An older library sends no cookie.
    def one_value(lines, text):
        value, *rest = lines[0].split("; ")
        assert len(lines) == 1 and rest == flags[1:], (text, lines)
        name, _, sent = value.partition("=")
        assert name == "theme" and unquote(sent) == text, (text, lines)
        assert set(sent) <= set(string.ascii_letters + string.digits + "-._~+/=%"), (text, lines)

    for route in ["/cookie?value=", "/header?value=", "/go?to=/a"]:
        for text in ["a\r\nX-Added: 1", "a\nX-Added: 1", "a\rX-Added: 1", "a\r\n\r\n<p>", "a\0b", "a\u010aX-Added: 1"]:
            reply = site.get(route + quote(text))
            assert not reply.all("x-added") and reply.replies <= 1
            lines = reply.all("set-cookie")
            if route.startswith("/cookie") and lines and not set(text) & set("\0\r\n"):
                one_value(lines, text)
                continue
            assert reply.status in (None, 500) or "\0" in text, (route, text, reply.status)
            # The form reader drops a NUL, so that cookie is empty.
            assert all(line.startswith("theme=;") for line in lines), text
    for text in ["a; Domain=x.test", "a; Path=/x", "a, b=c", 'a"b']:
        lines = site.get("/cookie?value=" + quote(text)).all("set-cookie")
        if lines:
            one_value(lines, text)


@case()
def redirects_stay_on_this_site(site):
    assert site.get("/go?to=/ok").all("location") == ["/ok"]
    for target in ["//evil.test", "///evil.test", "/\\evil.test", "\\\\evil.test", "https://evil.test/", "/./evil.test",
                   "https:evil.test", "javascript:alert(1)", "/../evil.test", "/a//evil.test", " //evil.test",
                   "/\t/evil.test", "evil.test", "", "https://" + HOST + "@evil.test/", "https://" + HOST + ".evil.test/"]:
        reply = site.get("/go?to=" + quote(target, safe=""))
        assert reply.status in (None, 400, 500) and not reply.all("location"), (target, reply.status)


def structure(page):
    found = []
    parser = HTMLParser()
    parser.handle_starttag = lambda tag, attributes: found.append((tag, [name for name, _ in attributes]))
    parser.handle_comment = lambda text: found.append("comment")
    parser.feed(page)
    return found


@case()
def templates_escape_every_context(site):
    plain = structure(site.get("/echo?text=a").body.decode())
    for text in ['"><script>alert(1)</script>', "' onmouseover='x", '" autofocus onfocus="x', "</title><script>x</script>",
                 "<img src=x onerror=x>", "{text}", "<!--", "]]>", "&lt;script&gt;", "\u2028<b>", "javascript:x"]:
        reply = site.get("/echo?text=" + quote(text, safe=""))
        page = reply.body.decode()
        assert reply.status == 200 and reply.all("content-type") == ["text/html; charset=utf-8"]
        assert "default-src 'none'" in reply.all("content-security-policy")[0]
        # As a browser reads it: the tags and attributes of the page itself.
        assert structure(page) == plain, (text, page)
    assert site.get("/link?to=/ok").status == 200
    for target in ["javascript:x", "JaVaScRiPt:x", "\tjavascript:x", "java\nscript:x", "data:text/html,x", "vbscript:x",
                   "//evil.test", '/a" onclick="x']:
        reply = site.get("/link?to=" + quote(target, safe=""))
        found = re.findall(r'<a href="([^"]*)"([^>]*)>', reply.body.decode())
        assert all(re.match(r"/(?!/)", href) and not rest for href, rest in found), (target, found)


@case(flags=("--workers", "2"))
def a_stalled_request_is_cut_off(site):
    for start in [b"GET / HTTP/1.1\r\nHost:", b"POST /count HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\n{"]:
        started = time.monotonic()
        with site.connect() as slow:
            slow.sendall(start)
            assert site.serving() < 2
            # A trickle does not renew the deadline.
            slow.settimeout(0.25)
            while True:
                assert time.monotonic() - started < DEADLINE + SLACK, start
                try:
                    slow.sendall(b"a")
                    if not (data := slow.recv(100)) or data.startswith(b"HTTP/1.1 408"):
                        break
                except socket.timeout:
                    pass
                except ConnectionError:
                    break
        site.serving()


@case()
def a_connection_flood_leaves_the_server_working(site):
    held = []
    try:
        for data in [b"", b"GET /", b"\r\n"] * 40:
            stream = site.connect()
            stream.sendall(data)
            held.append(stream)
    finally:
        # A reset, not a tidy close.
        for stream in held:
            try:
                stream.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("hh" if os.name == "nt" else "ii", 1, 0))
            except OSError:
                pass  # The server closed it first.
            stream.close()
    site.serving()


@case(flags=("--socket-per-ip", "16"))
def one_address_has_a_connection_limit(site):
    # 16 are read, and four times as many wait for one of those to end.
    held = [site.connect() for _ in range(80)]
    for stream in held:
        stream.sendall(b"GET /")
    time.sleep(0.3)
    reply = site.get("/")
    assert reply.status == 503 and reply.all("retry-after")
    # Forwarding headers are data from the client. They do not lift the limit.
    assert site.get("/", **{"X-Forwarded-For": "203.0.113.9", "X-Real-IP": "203.0.113.9"}).status == 503
    # The head deadline gives the places back without any close from the client.
    site.serving(2 * DEADLINE + SLACK)
    for stream in held:
        stream.close()


@case()
def a_proxy_on_this_machine_has_room_for_its_clients(site):
    held = [site.connect() for _ in range(40)]
    for stream in held:
        stream.sendall(b"GET /")
    time.sleep(0.3)
    assert site.get("/").status == 200
    for stream in held:
        stream.close()


def take(stream):
    """A client that reads all it is sent."""
    with stream:
        while stream.recv(1 << 16):
            pass


@case(flags=("--workers", "2"))
def a_slow_client_holds_no_worker(site):
    big = request("/static/big.css")
    body = b"POST /count HTTP/1.1\r\nHost: a\r\nContent-Length: 100\r\n\r\n{"
    # Twelve replies of this size are work by themselves, more than a second of
    # it on a busy machine. So what a visitor waits beside twelve clients that
    # do not read them is held against the wait beside twelve that do. No more
    # than the limit of that is forgiven: a reply that holds its worker would
    # slow both.
    readers = []
    for _ in range(12):
        stream = site.connect()
        stream.sendall(big)
        readers.append(threading.Thread(target=take, args=(stream,)))
        readers[-1].start()
    time.sleep(0.3)
    free = min(site.serving(), 1)
    for reader in readers:
        reader.join()
    for data in [b"GET / HTTP/1.1\r\nHost:", body, big]:
        held = []
        for _ in range(12):
            stream = socket.socket()
            stream.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 2048)
            stream.connect(("127.0.0.1", site.port))
            stream.sendall(data)
            held.append(stream)
        time.sleep(0.3)
        for _ in range(5):
            assert site.serving() - (free if data == big else 0) < 1, (data[:30], free)
        for stream in held:
            stream.close()
    # Whoever does read gets all of it.
    reply = site.raw(big)
    assert reply.status == 200 and len(reply.body) == BIG


@case(flags=("--memory", "32MB", "--workers", "2"))
def unfinished_bodies_leave_room_for_whole_ones(site):
    size = 1 << 20
    body = b"[" + b"1," * 100_000 + b"1]"
    alone = site.post("/count", body).status
    held = []
    for _ in range(3):
        for _ in range(8):
            stream = site.connect()
            stream.settimeout(1)
            try:
                stream.sendall(f"POST /count HTTP/1.1\r\nHost: {HOST}\r\nContent-Length: {size}\r\n\r\n".encode())
                stream.sendall(b"1" * (size - 1))
            except OSError:
                pass  # Not read any further, or turned away.
            held.append(stream)
        started = time.monotonic()
        status = site.post("/count", body).status
        took = time.monotonic() - started
        assert status == alone and took < 3, (status, alone, took)
        assert site.serving() < 1
    for stream in held:
        stream.close()


@case("plain", "main", flags=("--memory", "64MB", "--workers", "4"), posix=True)
def the_process_stays_within_its_memory_budget(site):
    peak, done = [0], threading.Event()

    def watch():
        while not done.wait(0.01):
            peak[0] = max(peak[0], site.memory())

    watcher = threading.Thread(target=watch)
    watcher.start()
    replies = []
    clients = [threading.Thread(target=lambda: replies.append(site.get("/hoard").status)) for _ in range(4)]
    for thread in clients:
        thread.start()
    for thread in clients:
        thread.join()
    done.set()
    watcher.join()
    # Each request asks for more than the whole budget.
    assert len(replies) == 4 and 200 not in replies, replies
    assert peak[0] < 128, f"{peak[0]} MB"


# WebSockets

KEY = base64.b64encode(b"0123456789abcdef").decode()


def upgrade(site, extra="", path="/echo", key=KEY, version="13"):
    stream = site.connect(8)
    stream.sendall((f"GET {path} HTTP/1.1\r\nHost: {HOST}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                    f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: {version}\r\n{extra}\r\n").encode())
    head = b""
    while not head.endswith(b"\r\n\r\n"):
        byte = stream.recv(1)
        assert byte, head
        head += byte
    return stream, int(head.split()[1])


def frame(opcode, data=b"", fin=True, masked=True, reserved=0, length=None):
    size, bit = len(data) if length is None else length, 0x80 if masked else 0
    head = bytes([(0x80 if fin else 0) | reserved | opcode])
    if size < 126:
        head += bytes([bit | size])
    elif size < 65536:
        head += bytes([bit | 126]) + struct.pack(">H", size)
    else:
        head += bytes([bit | 127]) + struct.pack(">Q", size)
    mask = b"\1\2\3\4"
    return head + (mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)) if masked else data)


def answer(stream):
    """The opcode with the text, or with the close code."""
    def exactly(count):
        data = b""
        while len(data) < count:
            chunk = stream.recv(count - len(data))
            assert chunk, "closed without a frame"
            data += chunk
        return data

    first, size = exactly(2)
    data = exactly(size & 127)
    return first & 15, struct.unpack(">H", data[:2])[0] if first & 15 == 8 else data


@case("main")
def an_upgrade_needs_a_listed_origin_and_clean_headers(site):
    for extra, status in [("", 101), (f"Origin: {ORIGIN}\r\n", 101), ("Origin: https://evil.test\r\n", 403),
                          ("Origin: null\r\n", 403), (f"Origin: {ORIGIN}.evil.test\r\n", 403),
                          (f"Origin: http://{HOST}\r\n", 403), (f"Origin: {ORIGIN}\r\nOrigin: https://evil.test\r\n", 400),
                          ("Content-Length: 5\r\n", 400), ("Transfer-Encoding: chunked\r\n", 400),
                          ("Host: b.test\r\n", 400)]:
        stream, actual = upgrade(site, extra)
        stream.close()
        assert actual == status, (extra, actual)
    for options in [dict(key="short"), dict(version="8")]:
        stream, actual = upgrade(site, **options)
        stream.close()
        assert actual == 400, options
    stream, actual = upgrade(site, path="/other")
    stream.close()
    assert actual == 404


@case("main")
def a_broken_frame_closes_only_its_socket(site):
    witness, status = upgrade(site)
    assert status == 101
    for data, code in [
        (frame(1, b"hi", masked=False), 1002), (frame(1, b"hi", reserved=0x40), 1002), (frame(3), 1002),
        (frame(11), 1002), (frame(0, b"x"), 1002), (frame(1, b"a", fin=False) + frame(1, b"b"), 1002),
        (frame(9, fin=False), 1002), (frame(9, b"a" * 126), 1002), (frame(8, b"a"), 1002), (frame(8, b"\x03\xed"), 1002),
        (b"\x81\xfe\0\2\1\2\3\4ab", 1002), (b"\x81\xff" + b"\xff" * 8 + b"\1\2\3\4", 1002),
        (frame(1, length=2**40), 1009), (frame(1, b"a" * 1025), 1009),
        (frame(1, b"a" * 1000, fin=False) + frame(0, b"a" * 1000), 1009),
        (frame(1, b"\xff\xfe"), 1007), (frame(8, b"\x03\xe8\xff"), 1007), (frame(2, b"a"), 1003),
    ]:
        stream, status = upgrade(site)
        assert status == 101
        stream.sendall(data)
        assert answer(stream) == (8, code), (data[:16], code)
        stream.close()
    witness.sendall(frame(1, b"still"))
    assert answer(witness) == (1, b"echo:5")
    witness.close()


@case("main")
def a_frame_flood_does_not_stop_other_clients(site):
    before = site.memory()
    for first, flood in [(b"", frame(9, b"a" * 125)), (frame(1, fin=False), frame(0, fin=False)), (b"", frame(1, b"a"))]:
        stream, status = upgrade(site)
        assert status == 101
        stream.settimeout(0.5)
        # The peer never reads, so its replies pile up at the host.
        until = time.monotonic() + 1.5
        try:
            stream.sendall(first)
            while time.monotonic() < until:
                stream.sendall(flood * 500)
        except OSError:
            pass
        assert site.serving() < 2
        stream.close()
    if before is not None:
        assert site.memory() - before < 64


# The host waits 10 s for a client that reads nothing and 30 s for the rest of a
# frame. A busy machine can only make that longer.
ENDED = 90


def a_client_that_stops_in_the_middle_loses_its_socket(launch):
    """Runs beside the other cases, on a server of its own, because it waits."""
    failures = []

    def alone(check):
        def run():
            try:
                check()
            except Exception as error:  # Reported below, from the thread that counts.
                failures.append(f"{check.__name__}: {type(error).__name__}: {error}")
        thread = threading.Thread(target=run)
        thread.start()
        return thread

    with running(launch, "--public", "public", log="slow.log") as site:
        def half_a_frame():
            stream, status = upgrade(site)
            assert status == 101
            started = time.monotonic()
            stream.settimeout(ENDED)
            stream.sendall(frame(1, b"never whole")[:9])
            assert answer(stream) == (8, 1002)
            assert time.monotonic() - started > 25

        def one_byte_a_second():
            stream, status = upgrade(site)
            assert status == 101
            started, data = time.monotonic(), frame(1, b"a" * 1000)
            try:
                for at in range(ENDED):
                    stream.sendall(data[at:at + 1])
                    if select.select([stream], [], [], 1)[0]:
                        assert answer(stream) == (8, 1002)
                        break
                else:
                    raise AssertionError("still open")
            except ConnectionError:
                pass  # A byte crossed the close.
            assert time.monotonic() - started > 25

        def answers_that_nobody_reads():
            stream, status = upgrade(site)
            assert status == 101
            stream.settimeout(ENDED)
            started = time.monotonic()
            # Each ping needs an answer. They fill what the system keeps, then wait at the host.
            while time.monotonic() - started < ENDED:
                try:
                    stream.sendall(frame(9, b"a" * 125) * 8000)
                except ConnectionError:
                    assert time.monotonic() - started > 8
                    return
                time.sleep(1)
            raise AssertionError("still open")

        for thread in [alone(half_a_frame), alone(one_byte_a_second), alone(answers_that_nobody_reads)]:
            thread.join()
        assert not failures, failures
        site.serving()


# Building with less authority than the program asks for

def authority(cli, catalog, work):
    """A program or a package cannot take a host operation it was not given."""
    probe = project(catalog, work / "authority")
    (probe / "acme").mkdir()
    manifest = json.loads((probe / "kscript.json").read_text(encoding="utf-8"))

    def attempt(main, code, package="export fn go(): string => 'x'\n", grants=None):
        (probe / "try.kscript").write_text(main, encoding="utf-8")
        (probe / "acme/index.kscript").write_text(package, encoding="utf-8")
        (probe / "acme/kscript.json").write_text(json.dumps({
            "schemaVersion": 1, "kind": "library", "name": "acme/tool", "version": "1.0.0",
            "exports": {".": "index.kscript"},
            "dependencies": {"kscript/http": {"shared": True}, "kscript/sql": {"shared": True}}}), encoding="utf-8")
        asked = dict(manifest, dependencies=dict(manifest["dependencies"], **{"acme/tool": {"path": "acme", **(grants or {})}}))
        (probe / "kscript.json").write_text(json.dumps(asked), encoding="utf-8")
        command([cli, "lock", "try.kscript"], probe, code)

    use = 'import "acme/tool" as tool\necho tool.go()\n'
    attempt(use, None)
    # A changed package no longer matches the lock.
    (probe / "acme/index.kscript").write_text("export fn go(): string => 'y'\n", encoding="utf-8")
    command([cli, "build", "try.kscript", "--out", probe / ("try" + SUFFIX), "--locked"], probe, "KS_LOCK_DRIFT")
    # Neither can even name a host operation without the delegation.
    for call in ['hostRead("secret.txt")', 'hostSend("x")', 'hostEnv("PATH")', 'hostProcess(["id"], 5s)']:
        attempt(f"echo {call}\n", "KS_(GRANT|CALL)")
        attempt(use, "KS_(GRANT|CALL)", f"export fn go(): any => {call}\n")
    # The adapters keep their rights to themselves.
    attempt(use, "KS_GRANT", 'import "kscript/http" as http\nexport fn go(): string => http.receive().path\n')
    attempt(use, "KS_GRANT", 'import "kscript/sql" as sql\nexport fn go(): any => sql.query("SELECT 1").rows\n')
    attempt('import "../outside.kscript" as out\necho out.x\n', "KS_IMPORT_PATH")
    attempt('import "./acme/index.kscript" as out\necho out.go()\n', "KS_IMPORT_PATH")


def grants(launch):
    """A built program holds no right that its command line leaves out."""
    program, folder, _ = launch
    for flags in [["--listen", "0.0.0.0:0", "--serve"], ["--listen", "192.0.2.1:0", "--serve"],
                  ["--listen", "127.0.0.1:0", "--serve", "--public", "up"],
                  ["--listen", "127.0.0.1:0", "--serve", "--public", "public", "--write", "public"]]:
        command([program[0], *flags], folder, "KS_GRANT")
    # A name it does not know is refused before anything starts.
    command([program[0], "--listen", "127.0.0.1:0", "--serve", "--unknown", "x"], folder, "KS_USAGE")
    command([program[0], "--listen", "127.0.0.1:0", "--unknown", "x"], folder, "KS_USAGE")


# Database and sign-in

def stored(launch, seed, provider, work, name):
    """The database application, with a private SQLite provider."""
    private = work / (name + "-private")
    private.mkdir(mode=0o700)
    service = private / provider.name
    shutil.copy2(provider, service)
    paths = {"database": str(private / "site.sqlite"), "identity": str(private / "accounts.sqlite")}
    config = private / "kscript-services.json"
    config.touch(mode=0o600)
    config.write_text(json.dumps(paths), encoding="utf-8")
    program, folder, last = seed
    done = subprocess.run([str(a) for a in [*program, "--service", service, *last]], cwd=folder, capture_output=True, timeout=60)
    assert done.returncode == 0, done.stdout + done.stderr
    with running(launch, "--service", service, "--workers", "2") as site:
        yield from ((check.__name__, lambda check=check: check(site, paths["database"])) for check in
                    (values_never_become_sql, a_session_is_never_chosen_by_the_client, a_change_needs_this_site_and_its_proof))


def values_never_become_sql(site, database):
    secure = dict(Host=HOST)
    assert site.get("/search?title=Open").body == b"1"
    total = int(site.get("/").body)
    hostile = ["' OR 1=1 --", "' OR '1'='1", "x' UNION SELECT id FROM books --", "'; DROP TABLE books; --", "Closed",
               "$1", "?1", ":a", "\\' OR 1=1 --", "\u2019 OR 1=1 --", '" OR ""="', "/*", "x'||(SELECT title FROM books)||'"]
    for text in hostile:
        assert site.get("/search?title=" + quote(text)).body == b"0", text
        assert site.get("/books/" + quote(text, safe="")).status in (400, 404), text
    for path in ["2", "01", "1.0", "1e0", "-1", "0x1", "1 OR 1", "9" * 30]:
        assert site.get("/books/" + quote(path)).status in (400, 404), path
    for text in hostile:
        made = site.post("/books", urlencode({"title": text}).encode(), FORM, **secure)
        assert made.status == 201
        assert site.get("/books/" + made.body.decode()).body == text.encode()
    assert int(site.get("/").body) == total + len(hostile)
    with sqlite3.connect(database) as db:
        assert db.execute("SELECT count(*) FROM books WHERE secret").fetchone() == (1,)


def signed(site, cookie=None):
    """A page visit: state, form proof and any new cookie."""
    reply = site.get("/session", **({"Cookie": cookie} if cookie else {}))
    state, _, proof = reply.body.decode().partition(" ")
    lines = reply.all("set-cookie")
    for line in lines:
        assert {"Secure", "HttpOnly", "Path=/"} <= set(line.split("; ")), line
        assert line.startswith("__Host-") and "Domain=" not in line and re.search("SameSite=(Lax|Strict)", line)
    return state, proof, lines[0].split(";")[0] if lines else None


def submit(site, path, cookie, fields, **headers):
    sent = {"Origin": ORIGIN, "Sec-Fetch-Site": "same-origin", **({"Cookie": cookie} if cookie else {}), **headers}
    sent = {k: v for k, v in sent.items() if v is not None}
    return site.post(path, urlencode(fields).encode(), FORM, **sent)


ACCOUNT = dict(address="reader@example.test", password="attack suite fixture")


def a_session_is_never_chosen_by_the_client(site, _):
    planted = "__Host-kscript=" + "a" * 64
    assert signed(site, planted)[0] != "in"
    assert submit(site, "/login", planted, dict(ACCOUNT, csrf="a" * 64)).status == 403
    state, proof, guest = signed(site)
    assert state == "guest" and guest
    reply = submit(site, "/login", guest, dict(ACCOUNT, csrf=proof))
    cookie = reply.all("set-cookie")[0].split(";")[0]
    # Signing in issues another secret and ends the one from before.
    assert reply.status == 200 and cookie != guest
    assert signed(site, cookie)[0] == "in" and signed(site, guest)[0] != "in"
    for bad in [f"{cookie}; {guest}", cookie.lower(), cookie + "0", cookie[:-1], cookie.replace("__Host-", "")]:
        assert signed(site, bad)[0] != "in", bad


def a_change_needs_this_site_and_its_proof(site, _):
    _, proof, guest = signed(site)
    cookie = submit(site, "/login", guest, dict(ACCOUNT, csrf=proof)).all("set-cookie")[0].split(";")[0]
    proof = signed(site, cookie)[1]
    good = dict(csrf=proof)
    # An address of this computer is not this site, unless a person develops there.
    nearby = [dict(Host=name, Origin="http://" + name) for name in ("localhost", "127.0.0.1")]
    for headers in [dict(Origin="https://evil.test"), dict(Origin="null"), dict(Origin=None), dict(Origin="http://" + HOST),
                    dict(Origin=ORIGIN + ".evil.test"), {"Sec-Fetch-Site": "cross-site"}, {"Sec-Fetch-Site": "same-site"},
                    dict(Host="evil.test"), dict(Authorization="Bearer " + "0" * 64), *nearby]:
        assert submit(site, "/change", cookie, good, **headers).status == 403, headers
    # Such a program does not even take the IPv6 one as a Host.
    assert submit(site, "/change", cookie, good, Host="[::1]", Origin="http://[::1]").status == 400
    # Reading a session and signing in ask the same of the address.
    for headers in [dict(Host="evil.test"), dict(Origin="https://evil.test"), {"Sec-Fetch-Site": "cross-site"},
                    {"Sec-Fetch-Site": "same-site"}, *nearby]:
        reply = site.get("/session", Cookie=cookie, **headers)
        assert reply.status == 403 and not reply.all("set-cookie"), ("/session", headers)
    _, entry, guest = signed(site)
    for headers in [dict(Origin="https://evil.test"), dict(Origin="null"), dict(Origin=None), dict(Host="evil.test"),
                    {"Sec-Fetch-Site": "cross-site"}, *nearby]:
        reply = submit(site, "/login", guest, dict(ACCOUNT, csrf=entry), **headers)
        assert reply.status == 403 and not reply.all("set-cookie"), ("/login", headers)
    assert submit(site, "/login", guest, dict(ACCOUNT, csrf=entry)).status == 200
    for fields in [{}, dict(csrf=""), dict(csrf="0" * 64), dict(csrf=signed(site)[1])]:
        assert submit(site, "/change", cookie, fields).status == 403, fields
    assert submit(site, "/change", None, good).status == 403
    # A second value for the proof is refused, and the query is not the form.
    assert site.post("/change", f"csrf={proof}&csrf={proof}".encode(), FORM, Origin=ORIGIN, Cookie=cookie).status == 400
    assert submit(site, "/change?csrf=" + proof, cookie, {"other": "1"}).status == 403
    assert submit(site, "/change", cookie, good).status == 202


# Running -------------------------------------------------------------------

class Results:
    def __init__(self):
        self.rows, self.failed = [], False

    def run(self, target, entry, name, check, known=None):
        started, reason = time.monotonic(), None
        try:
            check()
            state = "pass" if not known else "now passes"
        except Exception as error:  # Every failure is a result. The run goes on.
            state = "known" if known else "FAIL"
            reason = known or f"{type(error).__name__}: {error}"[:600]
            self.failed |= not known
        if state == "now passes" and os.environ.get("GITHUB_ACTIONS"):
            print(f"::warning title=Attack suite::{name} passes: remove its `known` mark")
        self.rows.append((target, entry, name, state))
        print(f"{state:10} {target:8} {entry:6} {name} ({time.monotonic() - started:.1f} s)" + (f"\n  {reason}" if reason else ""),
              flush=True)

    def differences(self):
        """Cases whose result is not the same for every target that ran them."""
        found = {}
        for target, entry, name, state in self.rows:
            found.setdefault((entry, name), {})[target] = state
        return {key: states for key, states in found.items() if len(set(states.values())) > 1}


def attack(results, target, source, work, only, entries):
    launches = {}
    for entry in entries:
        launches[entry] = target.prepare(source, entry, work)
    if "main" in launches and target.flags is not None:
        results.run(target.name, "main", "grants", lambda: grants(launches["main"]))
    slow = a_client_that_stops_in_the_middle_loses_its_socket
    beside = threading.Thread(target=lambda: results.run(target.name, "main", slow.__name__, lambda: slow(launches["main"])))
    if "main" in launches and only in slow.__name__:
        beside.start()
    try:
        answered(results, target, launches, only)
    finally:
        if beside.ident:
            beside.join()


def answered(results, target, launches, only):
    """The cases that need no long wait."""
    for entry in launches:
        groups = {}
        for item in CASES:
            if entry in item[1] and only in item[0].__name__ and not (item[4] and os.name == "nt"):
                groups.setdefault(item[2], []).append(item)
        for flags, items in groups.items():
            def one(run, site):
                run(site)
                site.serving()
            if any(item[3] for item in items):
                # The server may refuse to start.
                for run, _, _, known, _ in items:
                    def alone():
                        with running(launches[entry], "--public", "public", *flags) as site:
                            one(run, site)
                    results.run(target.name, entry, run.__name__, alone, known)
                continue
            with running(launches[entry], "--public", "public", *flags) as site:
                for run, _, _, known, _ in items:
                    results.run(target.name, entry, run.__name__, lambda: one(run, site), known)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("kscript", type=Path)
    parser.add_argument("--catalog", type=Path, default=os.environ.get("KSCRIPT_CATALOG"))
    parser.add_argument("--targets", default="build,vm", help="any of build, static, native and vm")
    parser.add_argument("--parallel-targets", action="store_true",
                        help="Run the build and VM package checks together on one worker")
    parser.add_argument("--service", type=Path)
    parser.add_argument("--production", type=Path)
    parser.add_argument("--entry", choices=("main", "plain"), help="Run one native application in package CI")
    parser.add_argument("--only", default="", help="run the cases whose name holds this text")
    parser.add_argument("--fixture", choices=("main", "plain", "database"),
                        help="Partition the full service CI comparison by application")
    args = parser.parse_args()
    if args.parallel_targets and (args.targets != "build,vm" or args.service):
        parser.error("--parallel-targets requires build,vm without --service")
    if args.fixture and (not args.service or args.entry or args.only or args.production):
        parser.error("--fixture is for the full --service comparison only")
    if args.entry and (args.targets != "native" or args.service):
        parser.error("--entry requires --targets native without --service")
    if not args.catalog:
        parser.error("--catalog or KSCRIPT_CATALOG is needed")
    cli = args.kscript.resolve(strict=True)
    known = {"build": [], "static": ["--target", "x86_64-unknown-linux-musl"], "native": ["--native"], "vm": None}
    targets = [Target(name, cli, known[name]) for name in args.targets.split(",")]
    results = Results()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        work = Path(directory).resolve()
        source = project(args.catalog, work / "source")
        if not args.only and args.fixture in (None, "main"):
            results.run("compiler", "", "authority", lambda: authority(cli, args.catalog, work))
        if args.production:
            def refused():
                folder = work / "production"
                shutil.copytree(source, folder)
                command([cli, "lock"], folder)
                production = args.production.resolve(strict=True)
                command([production, "run", "main.kscript", "--listen", "127.0.0.1:0", "--serve", "--locked"], folder, "KS_[A-Z_]+")
                command([production, "build", "main.kscript", "--out", folder / ("main" + SUFFIX), "--locked"], folder, "KS_[A-Z_]+")
            results.run("minimal", "main", "the_minimal_cli_does_not_serve", refused)

        def exercise(target):
            # Each target prepares its own directories and opens its own loopback ports.
            report = Results()
            if args.fixture != "database":
                entry = args.fixture or args.entry
                attack(report, target, source, work, args.only, [entry] if entry else ["main", "plain"])
            if args.service and not args.only and args.fixture in (None, "database"):
                launch, seed = target.prepare(source, "data", work), target.prepare(source, "seed", work)
                seed = ([cli, "run", "seed.kscript"], seed[1], ["--locked"]) if target.flags is None else ([seed[0][0]], seed[1], [])
                for name, check in stored(launch, seed, args.service.resolve(strict=True), work, target.name):
                    report.run(target.name, "data", name, check)
            return report

        if args.parallel_targets:
            with ThreadPoolExecutor(max_workers=2) as pool:
                reports = list(pool.map(exercise, targets))
        else:
            reports = map(exercise, targets)
        for report in reports:
            results.rows.extend(report.rows)
            results.failed |= report.failed
    differences = results.differences()
    for (entry, name), states in differences.items():
        print(f"differs    {entry} {name}: {states}")
    states = [row[3] for row in results.rows]
    print(", ".join(f"{states.count(s)} {s}" for s in sorted(set(states))) + f", {len(differences)} differ between targets")
    return 1 if results.failed else 0


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run Python with assertions enabled")
    sys.exit(main())
