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
        "docs/language/index.html", "docs/guide/index.html", "docs/0.13.0/index.html")
RELEASES = ("v/index.json", "v/latest/SHA256SUMS", "v/0.71.0/SHA256SUMS", "docs/0.71.0/guide.html",
            "docs/0.71.0/guide/web.html", "docs/0.71.0/guide/http/views.html", "docs/0.71.0/fr/guide/web.html",
            "docs/0.71.0/reference/methods/int.html")


class Required(unittest.TestCase):
    def test_nginx_is_there_when_it_has_to_be(self):
        if os.environ.get("NGINX_REQUIRED") == "1":
            self.assertIsNotNone(NGINX)

    def test_native_redirect_targets_are_built_pages(self):
        built = ROOT / "target/site"
        if not built.is_dir():
            self.skipTest("the site is not built")
        targets = re.findall(r'"~\^/docs/[^"]+"\s+(/docs/\S+/);', (CONF / "nginx.conf").read_text())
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
        for old, new in (("/usr/share/nginx/html", str(base / "html")), ("/srv/kscript", str(base / "srv")),
                         ("/etc/nginx/security-headers.conf", str(CONF / "security-headers.conf")),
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

    def test_pages_and_folders(self):
        self.assert_serves("/", "html:index.html")
        self.assert_serves("/download/", "html:download/index.html")
        self.assert_moves("/download", "/download/", 301)
        self.assert_moves("/docs", "/docs/", 301)
        self.assert_serves("/nothing", "html:404.html", 404)

    def test_old_docs_addresses(self):
        self.assert_moves("/docs/guide/web", "/docs/0.71.0/guide/web")
        self.assert_moves("/docs/guide/http/views", "/docs/0.71.0/guide/http/views")
        self.assert_moves("/docs/reference/methods/int", "/docs/0.71.0/reference/methods/int")
        self.assert_moves("/docs/fr/guide/web", "/docs/0.71.0/fr/guide/web")
        self.assert_moves("/docs/guide/install/updating", "/docs/install/")
        self.assert_moves("/docs/web/", "/docs/guide/web")
        self.assert_moves("/docs/latest/guide/web", "/docs/guide/web")
        self.assert_moves("/docs/0.60.0/fr/0.59.0/guide/web", "/docs/0.59.0/fr/guide/web")
        self.assert_serves("/docs/guide/", "html:docs/guide/index.html")
        self.assert_serves("/docs/language/", "html:docs/language/index.html")
        self.assert_serves("/docs/guide/unknown", "html:404.html", 404)

    def test_release_docs(self):
        self.assert_serves("/docs/0.13.0/", "html:docs/0.13.0/index.html")
        self.assert_serves("/docs/0.71.0/guide/web", "srv:docs/0.71.0/guide/web.html")
        self.assert_serves("/docs/0.71.0/guide", "srv:docs/0.71.0/guide.html")
        self.assert_moves("/docs/0.71.0", "/docs/0.71.0/", 301)
        self.assert_serves("/docs/0.71.0/unknown", "html:404.html", 404)

    def test_release_files(self):
        self.assert_moves("/latest", "/v/latest/")
        for path in ("/v/index.json", "/v/0.71.0/SHA256SUMS", "/v/latest/SHA256SUMS"):
            status, headers, _ = self.get(path)
            self.assertEqual((status, headers.get("Access-Control-Allow-Origin")), (200, "*"), path)
        self.assertIn("immutable", self.get("/v/0.71.0/SHA256SUMS")[1]["Cache-Control"])
        self.assertEqual(self.get("/v/latest/SHA256SUMS")[1]["Cache-Control"], "no-cache")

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
