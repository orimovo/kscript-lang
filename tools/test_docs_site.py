"""Documentation builder checks. Full rendering runs in the pinned docs environment."""
from html import unescape
from importlib.util import find_spec
import json
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import unittest

import docs_site as site

HAS_RENDERER = find_spec("markdown_it") is not None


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
                       b'<a href="javascript:alert(1)">Click</a>', b'<p id="a"></p><p id="a"></p>'):
            with self.subTest(markup=markup), self.assertRaises(ValueError):
                site.validate({"/": markup})

    def test_reject_external_file_and_invalid_links(self):
        with TemporaryDirectory() as directory:
            root = Path(directory) / "repo"
            root.mkdir()
            path = root / "README.md"
            path.touch()
            (root.parent / "outside").touch()
            for url in ("../outside", "%2e%2e/outside", "missing.md", "//example.org",
                        "file:///tmp/input", "data:text/html,test", "javascript:alert(1)"):
                with self.subTest(url=url), self.assertRaises(ValueError):
                    site.link(root, path, url, {}, "main")

    def test_text_only_diagram_with_fallback_for_unknown_syntax(self):
        chart = 'flowchart LR\nA{"Value?"} -- yes --> B["<ok>"]\nA -->|no| C[Fail]'
        result = site.flowchart(chart, "source")
        self.assertIn("&lt;ok&gt;", result)
        self.assertIn("no →", result)
        self.assertIn("yes →", result)
        self.assertEqual(site.flowchart("flowchart LR\nA -.-> B", "source"), "source")

    def test_leave_unmanaged_output_alone(self):
        with TemporaryDirectory() as directory:
            target = Path(directory)
            (target / "site").mkdir()
            original = target / "site/index.html"
            original.write_bytes(b"existing")
            with self.assertRaisesRegex(ValueError, "unmanaged"):
                site.write({"/": b"new"}, target)
            self.assertEqual(original.read_bytes(), b"existing")


@unittest.skipUnless(HAS_RENDERER, "Install site/requirements.txt for rendering checks")
class Rendering(unittest.TestCase):
    def test_rendered_markdown_is_inert(self):
        with TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            path = root / "example.md"
            path.write_text(
                '# Safe\n\n<script>alert(1)</script>\n\n[Bad](javascript:alert(1))\n\n'
                '```kscript\necho "</code></pre><img onerror=run()>"\n```\n\n'
                '## Same\n\n## Same\n\n[Second](#same-1)\n', encoding="utf-8")
            result = site.chapter(root, path, {path: "/docs/example/"}, "main")
            self.assertNotIn("<script>", result.body)
            self.assertNotIn("<img", result.body)
            self.assertNotIn('href="javascript:', result.body)
            self.assertIn('&lt;script&gt;', result.body)
            self.assertIn('id="same-1"', result.body)
            self.assertIn('href="/docs/example/#same-1"', result.body)



@unittest.skipUnless(HAS_RENDERER and (__name__ == "__main__" or os.getenv("KSCRIPT_CLI")),
                     "Run tools/test_docs_site.py with the native KScript CLI")
class NativeRendering(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = site.build()

    def test_homepage_examples_run_with_the_documented_answers(self):
        examples = dict(re.findall(
            r'<span class="window-title">([^<]+)</span>\s*</figcaption>\s*'
            r'<div class="window-code">\s*<pre><code>(.*?)</code></pre>', self.files["/"].decode(), re.S))
        cli = Path(os.environ.get("KSCRIPT_CLI", site.ROOT / "target/debug/kscript")).resolve()
        for filename, expected in (("hello.kscript", "joan owes GBP 37.50"),
                                   ("invoice.kscript", "example.com owes GBP 37.50"),
                                   ("company.kscript", "joan at company 42")):
            with self.subTest(filename=filename), TemporaryDirectory() as temp:
                source = unescape(re.sub("<[^>]*>", "", examples[filename]))
                (Path(temp) / filename).write_text(source, encoding="utf-8")
                result = subprocess.run([cli, "run", filename, "--json"], cwd=temp,
                                        capture_output=True, check=True, timeout=10)
                self.assertEqual(json.loads(result.stdout)["result"]["output"], expected)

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

    def test_site_is_repeatable_and_all_chapters_are_searchable(self):
        files = self.files
        self.assertEqual(files, site.build())
        self.assertIn(b"hello.kscript", files["/"])
        self.assertIn(b"kscript make app my-app", files["/"])
        self.assertIn(b"kscript make app site --web", files["/"])
        self.assertIn(b"kscript make lib acme/pricing pricing", files["/docs/scaffolding/"])
        self.assertIn(b'class="hero-logo"', files["/"])
        self.assertIn(b'class="sidebar"', files["/docs/"])
        self.assertNotIn(b'data-ks-', files["/"])
        self.assertNotIn(b'/_ks/', files["/"])
        self.assertNotIn(b'kscript/master', files["/"])
        self.assertTrue(all(url.endswith(("/", ".css", ".js", ".html", ".svg", ".txt", ".woff2", ".png", ".webp"))
                            or url == "/assets/search.json" for url in files))
        self.assertIn(b'<table>', files["/docs/"])
        self.assertIn(b'Content-Security-Policy', files["/docs/guide/"])
        self.assertIn(b'/blob/main/install.sh', files["/docs/install/"])
        self.assertIn(b'href="/docs/guide/"', files["/404.html"])
        chapters = {"/docs/"} | {
            "/" + path.relative_to(site.ROOT).with_suffix("").as_posix() + "/"
            for path in (site.ROOT / "docs").rglob("*.md")
        }
        self.assertEqual(chapters, {url for url in files if url.startswith("/docs/")})
        sections = json.loads(files["/assets/search.json"])
        self.assertEqual(chapters, {entry["url"].split("#")[0] for entry in sections})
        for section in sections:
            url, anchor = section["url"].split("#")
            self.assertIn(f'id="{anchor}"', files[url].decode())

    def test_snapshot_uses_own_links_search_and_assets(self):
        files = site.build(version="1.2.3")
        snapshot = "/docs/1.2.3/"
        guide = files[snapshot + "guide/"]
        self.assertIn(b'href="/docs/1.2.3/install/"', guide)
        self.assertIn(b'src="/docs/1.2.3/assets/docs.js"', guide)
        self.assertIn(b'href="/docs/"', guide)
        self.assertIn(b'/blob/v1.2.3/docs/guide.md', guide)
        self.assertIn(b'href="/docs/install/"', files["/docs/guide/"])
        self.assertIn(b'href="/docs/1.2.3/scaffolding/">Projects and generators', guide)
        self.assertIn(b'href="/docs/scaffolding/">Projects and generators', files["/docs/guide/"])
        index = json.loads(files[snapshot + "assets/search.json"])
        self.assertTrue(index and all(section["url"].startswith(snapshot) for section in index))
        self.assertFalse(any(url.startswith("/v/") for url in files))


if __name__ == "__main__":
    if not HAS_RENDERER:
        raise SystemExit("Install site/requirements.txt to run the rendering checks")
    unittest.main()
