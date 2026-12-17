"""Deploy, archive and smoke-test checks. No host, key, registry or secret is real."""
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import tarfile
import threading
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import docs_archive as archive
import docs_deploy as deploy
import docs_smoke as smoke
import docs_site as site

ROOT = Path(__file__).resolve().parents[1]
VALUES = {
    "KSCRIPT_DOCS_HOST": "needle-host.example.org", "KSCRIPT_DOCS_USER": "needle-user",
    "KSCRIPT_DOCS_FOLDER": "/srv/needle-folder", "KSCRIPT_DOCS_REGISTRY": "needle-registry.example.org",
    "KSCRIPT_DOCS_IMAGE": "needle/site", "KSCRIPT_DOCS_DIGEST": "sha256:" + "a" * 64,
}


def has_provider():
    path = os.environ.get("KSCRIPT_CATALOG")
    try:
        return bool(path) and "kscript-docs-site/kscript.json" in json.loads(Path(path).read_bytes())["files"] \
            and Path(os.environ.get("KSCRIPT_CLI", ROOT / "target/debug/kscript")).is_file()
    except (OSError, ValueError, KeyError):
        return False


class Environment(unittest.TestCase):
    def test_each_missing_or_empty_variable_fails_before_anything_runs(self):
        for name in deploy.NAMES:
            for environ in ({k: v for k, v in VALUES.items() if k != name}, {**VALUES, name: ""}):
                with self.subTest(name=name), patch.object(deploy, "stage") as stage:
                    ran = []
                    with self.assertRaises(deploy.Refused) as caught:
                        deploy.execute("staging", "x/kscript-docs-deploy", environ=environ, run=lambda *a, **k: ran.append(a))
                    self.assertEqual(caught.exception.code, "KS_DOCS_ENV_MISSING")
                    self.assertFalse(ran)
                    stage.assert_not_called()

    def test_preflight_fails_closed_before_anything_is_built_or_pushed(self):
        good = {**VALUES, "KSCRIPT_DOCS_DOMAIN": "docs.example.org", "SSH_KEY": "k", "SSH_KNOWN_HOSTS": "h",
                "REGISTRY_USER": "u", "REGISTRY_TOKEN": "t", "NEED_REGISTRY": "1"}
        deploy.preflight(good)
        for name in (*deploy.NAMES, "KSCRIPT_DOCS_DOMAIN"):
            if name == "KSCRIPT_DOCS_DIGEST":
                continue
            with self.assertRaises(deploy.Refused) as caught:
                deploy.preflight({k: v for k, v in good.items() if k != name})
            self.assertIn(caught.exception.code, {"KS_DOCS_ENV_MISSING"})
        for name in ("SSH_KEY", "SSH_KNOWN_HOSTS", "REGISTRY_TOKEN", "REGISTRY_USER"):
            with self.assertRaises(deploy.Refused) as caught:
                deploy.preflight({**good, name: ""})
            self.assertEqual(caught.exception.code, "KS_DOCS_SECRET_MISSING")
        deploy.preflight({**good, "NEED_REGISTRY": "0", "REGISTRY_TOKEN": ""})
        for name, bad in (("KSCRIPT_DOCS_HOST", "a b.example.org"), ("KSCRIPT_DOCS_REGISTRY", "r.example.org/x"),
                          ("KSCRIPT_DOCS_IMAGE", "Site"), ("KSCRIPT_DOCS_DOMAIN", "x/y.example.org"), ("KSCRIPT_DOCS_USER", "root"),
                          ("KSCRIPT_DOCS_FOLDER", "/a/../b")):
            with self.assertRaises(deploy.Refused):
                deploy.preflight({**good, name: bad})

    def test_invalid_digest_fails_with_a_code(self):
        for bad in ("a" * 64, "sha256:" + "a" * 63, "sha256:" + "A" * 64, "sha256:" + "a" * 64 + "\n"):
            with self.subTest(bad=bad), self.assertRaises(deploy.Refused) as caught:
                deploy.execute("staging", "x", environ={**VALUES, "KSCRIPT_DOCS_DIGEST": bad}, run=None)
            self.assertEqual(caught.exception.code, "KS_DOCS_ENV_INVALID")

    def test_only_the_reviewed_executable_runs(self):
        with TemporaryDirectory() as folder:
            folder = Path(folder)
            good = folder / "kscript-docs-deploy"
            good.write_text("reviewed")
            root = folder / "root"
            (root / "site/deploy").mkdir(parents=True)
            (root / "site/deploy/executable.sha256").write_text(hashlib.sha256(b"reviewed").hexdigest() + "  kscript-docs-deploy\n")
            other = folder / "other"
            other.write_text("reviewed")
            changed = folder / "changed" / "kscript-docs-deploy"
            changed.parent.mkdir()
            changed.write_text("different")
            link = folder / "link" / "kscript-docs-deploy"
            link.parent.mkdir()
            link.symlink_to(good)
            for path in (other, changed, link, folder / "missing"):
                with self.subTest(path=path.name), self.assertRaises(deploy.Refused) as caught:
                    deploy.execute("staging", path, root=root, environ=VALUES, run=lambda *a, **k: self.fail("ran"))
                self.assertEqual(caught.exception.code, "KS_DOCS_EXECUTABLE")

    def test_the_cli_gets_only_the_named_variables(self):
        with TemporaryDirectory() as folder:
            folder = Path(folder)
            exe = folder / "kscript-docs-deploy"
            exe.write_text("reviewed")
            root = folder / "root"
            (root / "site/deploy").mkdir(parents=True)
            (root / "site/deploy/executable.sha256").write_text(hashlib.sha256(b"reviewed").hexdigest() + "  x\n")
            seen = {}

            def fake(project, *args, environ=None):
                seen.update(args=args, environ=environ)
                class Done:
                    returncode, stdout = 0, b""
                return Done()

            with patch.object(deploy, "stage"), patch.object(deploy, "catalogue_files", return_value={}):
                deploy.execute("staging", exe, root=root, run=fake,
                               environ={**VALUES, "PATH": "/bin", "SSH_PRIVATE_KEY": "never", "GITHUB_TOKEN": "never"})
            self.assertEqual(set(seen["environ"]) - {"PATH"}, set(deploy.NAMES))
            self.assertEqual([a for a in seen["args"] if a == "--pass-env"].__len__(), len(deploy.NAMES))
            self.assertNotIn("--unlocked", seen["args"])
            self.assertIn("--locked", seen["args"])

    def test_the_committed_files_hold_no_destination(self):
        for path in [*(ROOT / "site/deploy").glob("*"), ROOT / "site/environments.kscript", ROOT / ".github/workflows/docs.yml"]:
            text = path.read_text(encoding="utf-8")
            for token in ("BEGIN OPENSSH", "BEGIN RSA", "ssh-ed25519 ", "ssh-rsa ", "@sha256:" + "a" * 64):
                self.assertNotIn(token, text, path)
            self.assertNotRegex(text.replace("127.0.0.1", ""), r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b", path)

    @unittest.skipUnless(has_provider(), "needs a CLI and a catalogue that contains kscript/docs-site")
    def test_real_plan_and_lock_hold_names_only(self):
        with patch.dict(os.environ, VALUES):
            for env in ("staging", "production"):
                code, out = deploy.plan(env)
                self.assertEqual(code, 0, out)
                result = json.loads(out)["result"]
                self.assertEqual(result["required"], deploy.NAMES)
                for value in VALUES.values():
                    self.assertNotIn(value, out.decode())
        for path in (ROOT / "site/deploy").glob("*"):
            for value in VALUES.values():
                self.assertNotIn(value, path.read_text(encoding="utf-8"))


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

    def run_main(self, base, environ=None):
        err = io.StringIO()
        with patch("sys.stderr", err):
            code = smoke.main(["--base", base] if base else [], environ or {}, out=io.StringIO())
        return code, err.getvalue()

    def test_the_serving_build_must_be_the_deployed_one(self):
        base = self.serve({**self.GOOD, "build-id.txt": b"abc123\n"})
        smoke.smoke(base, environ={"KSCRIPT_DOCS_BUILD": "abc123"})
        with self.assertRaises(smoke.Failure) as caught:
            smoke.smoke(base, environ={"KSCRIPT_DOCS_BUILD": "other"})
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

    def test_the_domain_comes_from_the_environment_and_fails_closed(self):
        for environ, code in (({}, "KS_DOCS_ENV_MISSING"), ({"KSCRIPT_DOCS_DOMAIN": ""}, "KS_DOCS_ENV_MISSING"),
                              ({"KSCRIPT_DOCS_DOMAIN": "a b.example.org"}, "KS_DOCS_ENV_INVALID"),
                              ({"KSCRIPT_DOCS_DOMAIN": "localhost"}, "KS_DOCS_ENV_INVALID"),
                              ({"KSCRIPT_DOCS_DOMAIN": "x/y.example.org"}, "KS_DOCS_ENV_INVALID")):
            with self.subTest(environ=environ), patch.object(smoke, "get", side_effect=AssertionError("requested")):
                status, err = self.run_main(None, environ)
                self.assertEqual(status, 2)
                self.assertEqual(json.loads(err)["diagnostics"], [{"code": code}])
        self.assertEqual(smoke.base_from({"KSCRIPT_DOCS_DOMAIN": "docs.example.org"}), "https://docs.example.org")
        for base in ("http://example.org", "ftp://127.0.0.1", "file:///etc"):
            with self.assertRaises(smoke.Failure):
                smoke.base_from({}, base)


if __name__ == "__main__":
    unittest.main()
