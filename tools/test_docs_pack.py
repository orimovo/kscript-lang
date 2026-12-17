"""Tests for the docs archive and the smoke check. Standard library only."""
import hashlib
import http.server
import io
import json
from pathlib import Path
import tarfile
import threading
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import docs_archive as archive
import docs_smoke as smoke
import docs_site as site


class Archive(unittest.TestCase):
    FILES = {"/docs/1.2.3/": b"<p>one</p>", "/docs/1.2.3/a/": b"a", "/docs/1.2.3/assets/x.css": b"x", "/docs/other/": b"no"}

    def test_pack_is_reproducible_and_round_trips(self):
        data, digest = archive.pack(self.FILES, "1.2.3")
        again, same = archive.pack(dict(reversed(list(self.FILES.items()))), "1.2.3")
        self.assertEqual((data, digest), (again, same))
        restored = archive.unpack(data, digest, "1.2.3")
        self.assertEqual(restored, {k: v for k, v in self.FILES.items() if k.startswith("/docs/1.2.3/")})

    def test_refuses_tampering_and_unsafe_members(self):
        data, digest = archive.pack(self.FILES, "1.2.3")
        for bad, version in ((data + b"x", "1.2.3"), (data, "1.2.4"), (b"", "1.2.3"), (data, "../1.2.3")):
            with self.subTest(version=version), self.assertRaises(ValueError):
                archive.unpack(bad, digest, version)
        with self.assertRaises(ValueError):
            archive.unpack(data, "", "1.2.3")

        def make(members):
            raw = io.BytesIO()
            with tarfile.open(fileobj=raw, mode="w:gz") as tar:
                for name, kind, body in members:
                    info = tarfile.TarInfo(name)
                    info.type = kind
                    info.size = len(body)
                    if kind == tarfile.SYMTYPE:
                        info.linkname = "/etc/passwd"
                    tar.addfile(info, io.BytesIO(body))
            return raw.getvalue()

        index = ("docs/1.2.3/index.html", tarfile.REGTYPE, b"i")
        for members in ([index, ("docs/1.2.3/../x", tarfile.REGTYPE, b"x")], [index, ("/docs/1.2.3/x", tarfile.REGTYPE, b"x")],
                        [index, ("docs/2.0.0/x", tarfile.REGTYPE, b"x")], [index, ("docs/1.2.3/l", tarfile.SYMTYPE, b"")],
                        [index, ("docs/1.2.3/d", tarfile.DIRTYPE, b"")], [index, index], [("docs/1.2.3/a/index.html", tarfile.REGTYPE, b"a")]):
            blob = make(members)
            with self.subTest(members=[m[0] for m in members]), self.assertRaises(ValueError):
                archive.unpack(blob, hashlib.sha256(blob).hexdigest(), "1.2.3")

    def test_frozen_trees_are_merged_and_never_replace_built_files(self):
        data, digest = archive.pack({"/docs/1.0.0/": b"<p>old</p>", "/docs/1.0.0/versions.json": b"[]"}, "1.0.0")
        frozen = archive.unpack(data, digest, "1.0.0")
        built = {"/": b"x"}
        with patch.object(site, "render", lambda files, *a, **k: files.update(built)), \
                patch.object(site, "validate", lambda files: None):
            files = site.build(versions=["1.0.0"], frozen=frozen, hashes={"1.0.0": digest})
            self.assertIn("/docs/1.0.0/", files)
            with self.assertRaises(ValueError):
                site.build(frozen={"/": b"y"})

    def test_only_the_top_level_picker_has_digests(self):
        entries = json.loads(site.picker(["1.0.0"], {"1.0.0": "a" * 64}))["versions"]
        self.assertEqual(entries[1]["sha256"], "a" * 64)
        self.assertNotIn("sha256", json.loads(site.picker(["1.0.0"]))["versions"][1])


class Handler(http.server.SimpleHTTPRequestHandler):
    root = None

    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=self.root, **kwargs)

    def log_message(self, *args):
        pass

    def list_directory(self, path):
        self.send_error(404)

    def send_error(self, code, message=None, explain=None):
        page = (Path(self.root) / "404.html").read_bytes() if code == 404 else b"error"
        self.send_response(code)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(page)))
        self.end_headers()
        self.wfile.write(page)


class Smoke(unittest.TestCase):
    def serve(self, files):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        for name, data in files.items():
            path = Path(folder.name) / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        handler = type("H", (Handler,), {"root": folder.name})
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return f"http://127.0.0.1:{server.server_address[1]}"

    GOOD = {
        "index.html": b'<a href="/docs/">docs</a><link href="/assets/a.css" rel="stylesheet">',
        "docs/index.html": b'<a href="/">home</a><a href="https://elsewhere.invalid/x">out</a>',
        "404.html": b"<p>gone</p>", "docs/assets/search.json": b'[{"title":"a"}]', "assets/a.css": b"a{}",
        "docs/versions.json": b'{"versions":[]}',
    }

    def run_main(self, base, *extra):
        err = io.StringIO()
        with patch("sys.stderr", err):
            code = smoke.main(["--base", base, *extra], out=io.StringIO())
        return code, err.getvalue()

    def test_the_serving_build_must_be_the_deployed_one(self):
        base = self.serve({**self.GOOD, "build-id.txt": b"abc123\n"})
        smoke.smoke(base, build="abc123")
        with self.assertRaises(smoke.Failure) as caught:
            smoke.smoke(base, build="other")
        self.assertEqual(caught.exception.code, "KS_DOCS_SMOKE_BUILD")

    def test_a_healthy_site_passes(self):
        code, err = self.run_main(self.serve(self.GOOD))
        self.assertEqual((code, err), (0, ""))

    def test_each_failure_has_a_code(self):
        cases = {
            "KS_DOCS_SMOKE_PAGE": {k: v for k, v in self.GOOD.items() if k != "docs/index.html"},
            "KS_DOCS_SMOKE_SEARCH": {**self.GOOD, "docs/assets/search.json": b"[]"},
            "KS_DOCS_LINKS_BROKEN": {**self.GOOD, "docs/index.html": b'<a href="/missing/">x</a>'},
        }
        for code, files in cases.items():
            with self.subTest(code=code):
                status, err = self.run_main(self.serve(files))
                self.assertEqual(status, 2)
                self.assertEqual(json.loads(err)["diagnostics"], [{"code": code}])

    def test_the_base_must_be_https_or_loopback_and_nothing_is_requested_otherwise(self):
        for base in ("http://example.org", "ftp://127.0.0.1", "file:///etc", "", "https://u:p@example.org",
                     "https://example.org/x", "https://example.org/?q=1"):
            with self.subTest(base=base), patch.object(smoke, "get", side_effect=AssertionError("requested")):
                status, err = self.run_main(base)
                self.assertEqual(status, 2)
                self.assertEqual(json.loads(err)["diagnostics"], [{"code": "KS_DOCS_SMOKE_BASE"}])
        self.assertEqual(smoke.base_from("https://docs.example.org"), "https://docs.example.org")
        self.assertEqual(smoke.base_from("http://127.0.0.1:8080/"), "http://127.0.0.1:8080")


if __name__ == "__main__":
    unittest.main()
