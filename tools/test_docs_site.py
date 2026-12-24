"""Site builder checks. The full build needs a CLI with the docs feature and a
catalogue that contains kscript/docs."""
from html import escape, unescape
import json
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import unittest

import docs_site as site

def has_docs_library():
    path = os.environ.get("KSCRIPT_CATALOG")
    try:
        return bool(path) and "kscript-docs/kscript.json" in json.loads(Path(path).read_bytes())["files"]
    except (OSError, ValueError, KeyError):
        return False


class BuildSafety(unittest.TestCase):
    def test_version_does_not_control_output_paths(self):
        for version in ("latest", "../1.0.0", "0.1", "1.2.3/other", "v1.0.0"):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "version"):
                site.build(version=version)

    def test_previous_site_survives_promotion_and_restore_failures(self):
        from pathlib import Path
        from tempfile import TemporaryDirectory
        from unittest.mock import patch

        original = Path.rename
        for restore in (True, False):
            with TemporaryDirectory() as folder:
                root = Path(folder)
                site.write({"/assets/search.json": b"[]", "/": b"old"}, root)

                def fail(path, destination):
                    if path.name == "new" or (not restore and path.name == "site.previous"):
                        raise OSError("simulated promotion failure")
                    return original(path, destination)

                with patch.object(Path, "rename", fail), self.assertRaises(OSError):
                    site.write({"/assets/search.json": b"[]", "/": b"new"}, root)
                saved = root / ("site" if restore else "site.previous")
                self.assertEqual((saved / "index.html").read_bytes(), b"old")

    def test_detect_broken_fragment_asset_and_duplicate_ids(self):
        for markup in (b'<a href="/#missing">Link</a>', b'<img src="/assets/missing.png">',
                       b'<a href="javascript:alert(1)">Click</a>', b'<p id="a"></p><p id="a"></p>',
                       b'<a href="../gone/">Gone</a>'):
            with self.subTest(markup=markup), self.assertRaises(ValueError):
                site.validate({"/docs/a/": markup})

    def test_relative_links_resolve_against_the_page(self):
        site.validate({"/docs/a/": b'<a href="../b/#x">B</a>', "/docs/b/": b'<p id="x"></p>'})

    def test_leave_unmanaged_output_alone(self):
        with TemporaryDirectory() as directory:
            target = Path(directory)
            (target / "site").mkdir()
            original = target / "site/index.html"
            original.write_bytes(b"existing")
            with self.assertRaisesRegex(ValueError, "unmanaged"):
                site.write({"/": b"new"}, target)
            self.assertEqual(original.read_bytes(), b"existing")


@unittest.skipUnless(has_docs_library() and (__name__ == "__main__" or os.getenv("KSCRIPT_CLI")),
                     "Run tools/test_docs_site.py with a docs-enabled CLI and a catalogue that has kscript/docs")
class NativeRendering(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = site.build()

    def test_homepage_shows_the_text_of_the_example_files(self):
        # tools/test_site_samples.py runs the same files.
        def plain(markup):
            return unescape(re.sub("<[^>]*>", "", markup))

        def source(name):
            return (site.ROOT / "site/examples" / name).read_text(encoding="utf-8").strip()

        page = self.files["/"].decode()
        windows = dict(re.findall(
            r'<span class="window-title">([^<]+)</span>\s*</figcaption>\s*'
            r'<div class="window-code">\s*<pre><code>(.*?)</code></pre>', page, re.S))
        for name in ("hello.kscript", "big-files.kscript", "stars.kscript", "todos.kscript", "counter.kscript", "greeting.test.kscript"):
            with self.subTest(example=name):
                shown = next(code for title, code in windows.items() if title.rpartition("/")[2] == name)
                self.assertEqual(plain(shown), source(name))

        card = source("recipe-card.kscript").splitlines()
        looks = re.findall(r'<pre class="ide-gutter"[^>]*>(.*?)</pre>\s*<pre><code>(.*?)</code></pre>', page, re.S)
        self.assertGreaterEqual(len(looks), 3)
        for gutter, code in looks:
            numbers = [int(number) for number in re.findall(r"<span>(\d+)</span>", gutter)]
            self.assertEqual(plain(code).splitlines(), [card[number - 1] for number in numbers])

        calls = re.findall(r'<span class="run-file">([^<]+)</span>.*?<div class="run-editor">(.*?)</div>', page, re.S)
        self.assertEqual(len(calls), len(looks))
        for name, editor in calls:
            lines = [plain(line) for line in re.findall(r'<code class="ln"[^>]*>(.*?)</code>', editor, re.S)]
            self.assertEqual("\n".join(lines), source(name).split("\n\n")[-1])

    def test_modified_html_library_cannot_render(self):
        with TemporaryDirectory() as temp:
            project = Path(temp).resolve()
            cli = site.stage(site.ROOT, project)
            with (project / "kscript-html/src/index.kscript").open("a") as changed:
                changed.write("\n// changed package bytes\n")
            result = subprocess.run([cli, "check", "main.kscript", "--locked", "--json"], cwd=temp,
                                    capture_output=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(json.loads(result.stdout)["diagnostics"][0]["code"], "KS_LOCK_DRIFT")

    def test_site_is_repeatable_and_keeps_every_chapter_url(self):
        files = self.files
        self.assertEqual(files, site.build())
        self.assertIn(b"hello.kscript", files["/"])
        self.assertIn(b"kscript make app my-app", files["/"])
        self.assertIn(b'class="hero-logo"', files["/"])
        self.assertNotIn(b'data-ks-', files["/"])
        self.assertIn(b'href="/docs/guide/"', files["/404.html"])
        # Every chapter keeps its address: /docs/ for the README, /docs/NAME/ for the rest.
        chapters = {"/docs/"} | {
            "/" + path.relative_to(site.ROOT).with_suffix("").as_posix() + "/"
            for path in (site.ROOT / "docs").rglob("*.md")
        }
        self.assertTrue(chapters <= set(files), sorted(chapters - set(files)))
        self.assertIn(b'class="sidebar"', files["/docs/"])
        self.assertIn(b'Content-Security-Policy', files["/docs/guide/"])
        self.assertIn(b"../assets/docs-theme.css", files["/docs/guide/"])
        self.assertIn("/docs/assets/docs-theme.css", files)
        self.assertIn("/docs/assets/docs-menu.js", files)
        # The original base styles come first, then the theme and the additions, so the later ones win.
        page = files["/docs/guide/"].decode()
        order = [page.index(name) for name in ("docs.css", "docs-base.css", "docs-theme.css", "native.css")]
        self.assertEqual(order, sorted(order))
        # Search entries point at pages and anchors that exist.
        sections = json.loads(files["/docs/assets/search.json"])
        self.assertTrue(sections)
        for section in sections:
            url, _, anchor = section["url"].partition("#")
            page = "/docs/" + url
            self.assertIn(page, files)
            if anchor:
                # A type with parameters has < and > in its name.
                self.assertIn(f'id="{escape(anchor)}"', files[page].decode())
        # Libraries and the language reference are part of the same build.
        self.assertIn("/docs/lib/", files)
        self.assertIn("/docs/reference/", files)

    def test_pages_beside_the_homepage_link_each_other_and_show_the_releases(self):
        files = self.files
        for page in ("/download/", "/releases/", "/benchmarks/"):
            self.assertIn(page, files)
            self.assertIn(b'href="/download/"', files[page])
        self.assertIn(b'aria-current="page"', files["/download/"])
        self.assertIn(b"bench-table", files["/benchmarks/"])
        # Without release data the pages still build and say so.
        self.assertNotIn(b"rel-version", files["/releases/"])
        with TemporaryDirectory() as folder:
            data = Path(folder)
            (data / "releases.txt").write_text("1.2.3|2026-12-16|December 16, 2026|1\n", encoding="utf-8")
            (data / "files-1.2.3.txt").write_text("Linux x64 developer installer|kscript-setup-linux-x64-dev|1.0 MB\n", encoding="utf-8")
            (data / "notes-1.2.3.md").write_text("### Changed\n- A thing\n", encoding="utf-8")
            (data / "earlier.txt").write_text("1.2.3|2026-12-01|December 1, 2026|0\n0.71.0|2026-11-01|November 1, 2026|0\n", encoding="utf-8")
            for version in ("1.2.3", "0.71.0"):
                (data / f"files-cs-{version}.txt").write_text("Checksums|SHA256SUMS|1 KB\n", encoding="utf-8")
                (data / f"notes-cs-{version}.md").write_text("### Fixed\n- Another\n", encoding="utf-8")
            (data / "releases.json").write_text("[]", encoding="utf-8")
            built = site.build(releases=data)
        self.assertIn(b'id="v0.71.0"', built["/releases/"])
        self.assertIn(b'id="csharp-v1.2.3"', built["/releases/"])
        self.assertIn(b"orimovo/kscript/releases/download/v0.71.0/SHA256SUMS", built["/releases/"])
        self.assertNotIn(b"0.71.0", built["/download/"])
        self.assertIn("/assets/releases.json", built)
        self.assertIn(b'id="v1.2.3"', built["/releases/"])
        self.assertIn(b"releases/download/v1.2.3/kscript-setup-linux-x64-dev", built["/releases/"])
        self.assertIn(b"releases/download/v1.2.3/kscript-setup-linux-x64-dev", built["/download/"])
        self.assertIn(b'href="/releases/#v1.2.3"', built["/download/"])

    def test_the_installers_are_the_repository_files(self):
        for name in ("install.sh", "install.ps1"):
            self.assertEqual(self.files["/" + name], (site.ROOT / name).read_bytes(), name)

    def test_snapshot_is_independent_of_the_latest_docs(self):
        files = site.build(version="1.2.3", versions=["1.1.0"])
        snapshot = "/docs/1.2.3/"
        guide = files[snapshot + "guide/"].decode()
        self.assertIn('href="../install/"', guide)
        self.assertIn('/blob/main/docs/guide.md', guide)
        self.assertIn(snapshot + "assets/docs-theme.css", files)
        self.assertIn(b"/docs/1.2.3/assets/fonts/", files[snapshot + "assets/docs-theme.css"] + files[snapshot + "assets/native.css"])
        versions = json.loads(files[snapshot + "versions.json"])["versions"]
        self.assertEqual([v["version"] for v in versions], ["latest", "1.2.3", "1.1.0"])
        self.assertEqual(files["/docs/versions.json"], files[snapshot + "versions.json"])
        self.assertFalse(any(url.startswith("/v/") for url in files))
        self.assertFalse(any(url.startswith(snapshot + "install.") for url in files))

    def test_the_picker_keeps_the_releases_of_every_previous_list(self):
        with TemporaryDirectory() as folder:
            data = Path(folder)
            (data / "releases.txt").write_text("1.2.0|d|d|0\n1.1.0|d|d|0\n1.0.0|d|d|0\n", encoding="utf-8")
            lists = []
            for name, versions in (("main", ["latest", "1.1.0", "9.9.9"]), ("tag", ["1.2.0", "1.1.0", "../x"])):
                lists.append(data / name)
                lists[-1].write_text(json.dumps({"versions": [{"version": v} for v in versions]}), encoding="utf-8")
            self.assertEqual(site.earlier(lists, data), {"1.1.0", "1.2.0"})
            self.assertEqual(site.earlier(lists), {"1.1.0", "1.2.0", "9.9.9"})

    def test_the_native_releases_decide_the_latest_version(self):
        with TemporaryDirectory() as folder:
            data = Path(folder)
            (data / "releases.txt").write_text("0.13.0|2026-12-22|December 22, 2026|1\n0.2.0|2026-12-01|December 1, 2026|1\n", encoding="utf-8")
            for v in ("0.13.0", "0.2.0"):
                (data / f"files-{v}.txt").write_text("", encoding="utf-8")
                (data / f"notes-{v}.md").write_text("A thing\n", encoding="utf-8")
            built = site.build(releases=data)
        self.assertEqual(json.loads(built["/docs/versions.json"])["latest"], "0.13.0")
        self.assertNotIn("/v/index.json", built)


if __name__ == "__main__":
    unittest.main()
