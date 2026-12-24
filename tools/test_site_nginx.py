"""site/nginx/nginx.conf answers the addresses the original site answered.

Runs a real nginx on a small stand-in for the two folders it serves. Skipped where
nginx is not installed, unless NGINX_REQUIRED=1 (CI sets it)."""
import http.client
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
from tempfile import TemporaryDirectory
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
CONF = ROOT / "site/nginx"
NGINX = shutil.which("nginx")

SITE = ("index.html", "404.html", "download/index.html", "releases/index.html", "fr/index.html", "fr/404.html",
        "fr/download/index.html", "docs/index.html", "docs/versions.json", "docs/install/index.html",
        "docs/language/index.html", "docs/guide/index.html", "docs/reference/index.html", "docs/0.13.0/index.html", "v/index.json",
        "v/0.14.0/SHA256SUMS", "v/0.14.0/languages/package.json", "v/latest/SHA256SUMS",
        "install.sh", "install.ps1")
# The C# folders stay on the server. Nothing may send a reader to them.
RELEASES = ("v/index.json", "v/latest/SHA256SUMS", "v/latest/kscript-osx-arm64.tar.gz", "v/0.71.0/SHA256SUMS",
            "v/0.71.0/kscript-osx-arm64.tar.gz", "v/0.71.0/kscript-vscode.vsix", "v/0.70.0/kscript-vscode.vsix", "docs/0.12.0/index.html",
            "docs/0.12.0/guide/index.html", "docs/0.71.0/guide/web.html")


class Required(unittest.TestCase):
    def test_nginx_is_there_when_it_has_to_be(self):
        if os.environ.get("NGINX_REQUIRED") == "1":
            self.assertIsNotNone(NGINX)

    def test_native_redirect_targets_are_built_pages(self):
        built = ROOT / "target/site"
        if not built.is_dir():
            self.skipTest("the site is not built")
        targets = set(re.findall(r'"~\^/docs/[^"]+"\s+(/docs/\S*);', (CONF / "nginx.conf").read_text()))
        self.assertTrue(targets)
        for target in targets:
            self.assertTrue((built / target[1:] / "index.html").is_file(), target)


@unittest.skipUnless(NGINX, "nginx is not installed")
class Serve(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        base = Path(folder.name).resolve()
        for root, names in (("html", SITE), ("srv", RELEASES)):
            for name in names:
                path = base / root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(f"{root}:{name}")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            cls.port = probe.getsockname()[1]
        site = (CONF / "nginx.conf").read_text()
        for old, new in (("/usr/share/nginx/html", str(base / "html")), ("/srv/files", str(base / "srv")),
                         ("listen 8080;", f"listen 127.0.0.1:{cls.port};")):
            site = site.replace(old, new)
        (base / "site.conf").write_text(site)
        temps = "".join(f"{kind}_temp_path {base}/{kind};" for kind in ("client_body", "proxy", "fastcgi", "uwsgi", "scgi"))
        types = "include /etc/nginx/mime.types;" if Path("/etc/nginx/mime.types").is_file() else ""
        (base / "main.conf").write_text(
            f"daemon off; pid {base}/nginx.pid; error_log {base}/error.log; events {{}}\n"
            f"http {{ {types} {temps} access_log off; include {base}/site.conf; }}\n")
        server = subprocess.Popen([NGINX, "-p", str(base), "-c", str(base / "main.conf")])
        cls.addClassCleanup(server.wait, 10)
        cls.addClassCleanup(server.terminate)
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1", cls.port), 1).close()
                return
            except OSError:
                if server.poll() is not None:
                    break
                time.sleep(0.05)
        raise AssertionError("nginx did not start: " + (base / "error.log").read_text())

    def get(self, path, cookie=None):
        connection = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        self.addCleanup(connection.close)
        connection.request("GET", path, headers={"Cookie": cookie} if cookie else {})
        answer = connection.getresponse()
        return answer.status, dict(answer.getheaders()), answer.read().decode()

    def assert_moves(self, path, target, status=302, cookie=None):
        got, headers, _ = self.get(path, cookie)
        self.assertEqual((got, headers.get("Location")), (status, target), path)

    def assert_serves(self, path, body, status=200, cookie=None):
        got, _, text = self.get(path, cookie)
        self.assertEqual((got, text), (status, body), path)

    def test_health_and_security_headers(self):
        self.assert_serves("/healthz", "ok\n")
        _, headers, _ = self.get("/")
        self.assertEqual(headers.get("X-Content-Type-Options"), "nosniff")
        self.assertEqual(headers.get("X-Frame-Options"), "SAMEORIGIN")

    def test_installers_are_plain_text(self):
        for name in ("install.sh", "install.ps1"):
            self.assert_serves("/" + name, "html:" + name)
            headers = self.get("/" + name)[1]
            self.assertEqual(headers.get("Content-Type"), "text/plain; charset=utf-8", name)
            self.assertEqual(headers.get("Cache-Control"), "no-cache", name)
            self.assertEqual(headers.get("X-Content-Type-Options"), "nosniff", name)

    def test_pages_and_folders(self):
        self.assert_serves("/", "html:index.html")
        self.assert_serves("/download/", "html:download/index.html")
        self.assert_moves("/download", "/download/", 301)
        self.assert_moves("/docs", "/docs/", 301)
        self.assert_serves("/nothing", "html:404.html", 404)

    def test_old_docs_addresses_go_to_native_pages(self):
        for path, target in (("/docs/guide/web", "/docs/lib/web/"), ("/docs/guide/web/routing", "/docs/lib/web/"),
                             ("/docs/guide/http/views.html", "/docs/lib/http/"), ("/docs/guide/install/updating", "/docs/install/"),
                             ("/docs/guide/unknown", "/docs/guide/"), ("/docs/reference/methods/int", "/docs/reference/types/"),
                             ("/docs/reference/ai", "/docs/lib/ai/"), ("/docs/reference/core", "/docs/reference/"),
                             ("/docs/cli/make", "/docs/reference/cli/"), ("/docs/web/", "/docs/guide/web"),
                             ("/docs/guide.html", "/docs/guide/"), ("/docs/reference.html", "/docs/reference/"),
                             ("/docs/latest/guide/web", "/docs/guide/web"), ("/docs/fr/guide/web", "/docs/guide/web"),
                             ("/docs/0.71.0/guide/web", "/docs/guide/web"), ("/docs/0.65.3/fr/guide/web", "/docs/fr/guide/web")):
            self.assert_moves(path, target)
        self.assert_moves("/docs/0.71.0", "/docs", 302)
        self.assert_serves("/docs/guide/", "html:docs/guide/index.html")
        self.assert_serves("/docs/language/", "html:docs/language/index.html")
        self.assert_serves("/docs/nothing", "html:404.html", 404)

    def test_earlier_native_release_docs(self):
        self.assert_serves("/docs/0.13.0/", "html:docs/0.13.0/index.html")
        self.assert_serves("/docs/0.12.0/", "srv:docs/0.12.0/index.html")
        self.assert_moves("/docs/0.12.0", "/docs/0.12.0/", 301)
        self.assert_serves("/docs/0.12.0/unknown", "html:404.html", 404)

    def test_release_files(self):
        self.assert_moves("/latest", "/v/latest/")
        self.assert_serves("/v/index.json", "html:v/index.json")
        for path in ("/v/index.json", "/v/0.71.0/SHA256SUMS", "/v/latest/SHA256SUMS", "/docs/versions.json"):
            status, headers, _ = self.get(path)
            self.assertEqual((status, headers.get("Access-Control-Allow-Origin")), (200, "*"), path)
        self.assertIn("immutable", self.get("/v/0.71.0/SHA256SUMS")[1]["Cache-Control"])
        self.assertEqual(self.get("/v/latest/SHA256SUMS")[1]["Cache-Control"], "no-cache")
        status, headers, _ = self.get("/v/9.9.9/SHA256SUMS")
        self.assertEqual((status, headers["Cache-Control"]), (404, "no-cache"))

    def test_native_release_files_and_programs(self):
        self.assert_serves("/v/0.14.0/SHA256SUMS", "html:v/0.14.0/SHA256SUMS")
        self.assert_serves("/v/0.14.0/languages/package.json", "html:v/0.14.0/languages/package.json")
        self.assert_moves("/v/0.14.0", "/v/0.14.0/", 301)
        self.assertEqual(self.get("/v/0.14.0/")[0], 200)
        release = "https://github.com/orimovo/kscript-lang/releases/download/v0.14.0/"
        for name in ("kscript-macos-arm64-dev.zip", "kscript-setup-linux-x64-prod", "kscript-setup-windows-x64-dev.exe"):
            self.assert_moves("/v/0.14.0/" + name, release + name)
        # Only a version the site has, and only a release file's name.
        for path in ("/v/9.9.9/kscript-macos-arm64-dev.zip", "/v/0.14.0/other.zip", "/v/0.14.0/../9.9.9/kscript-macos-arm64-dev.zip"):
            self.assertEqual(self.get(path)[0], 404, path)

    def test_csharp_files_stay_and_never_mix_with_a_native_latest(self):
        self.assert_serves("/v/0.71.0/kscript-osx-arm64.tar.gz", "srv:v/0.71.0/kscript-osx-arm64.tar.gz")
        self.assert_serves("/v/latest/SHA256SUMS", "html:v/latest/SHA256SUMS")
        self.assertEqual(self.get("/v/latest/kscript-osx-arm64.tar.gz")[0], 404)
        # A FlowIDE that still runs C# reads the extension of "latest" by its old name.
        for version in ("0.14.0", "latest", "0.71.0"):
            self.assert_serves(f"/v/{version}/kscript-vscode.vsix", "srv:v/0.71.0/kscript-vscode.vsix")
        self.assert_serves("/v/0.70.0/kscript-vscode.vsix", "srv:v/0.70.0/kscript-vscode.vsix")
        self.assertEqual(self.get("/v/9.9.9/kscript-vscode.vsix")[0], 404)

    def test_languages(self):
        self.assert_moves("/?lang=fr", "/fr/?lang=fr")
        self.assert_moves("/download/", "/fr/download/", cookie="orimovo_lang=fr")
        self.assert_moves("/download/", "/fr/download/", cookie="lang=fr-CA")
        self.assert_moves("/fr/download/?lang=en", "/download/?lang=en")
        self.assert_serves("/fr/download/", "html:fr/download/index.html", cookie="orimovo_lang=en")
        self.assert_serves("/download/", "html:download/index.html", cookie="orimovo_lang=en")
        # German is not offered: its addresses go to English, and nothing moves to it.
        self.assert_moves("/de/download/", "/download/")
        self.assert_moves("/de", "/")
        self.assert_serves("/", "html:index.html", cookie="orimovo_lang=de")
        self.assert_serves("/fr/nothing", "html:fr/404.html", 404)


if __name__ == "__main__":
    unittest.main()
