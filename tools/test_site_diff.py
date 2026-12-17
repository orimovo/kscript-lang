"""site_diff.mjs: the route comparison of two built folders (no browser needed)."""
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest

TOOL = Path(__file__).resolve().parent / "site_diff.mjs"


@unittest.skipUnless(shutil.which("node"), "node is not installed")
class Routes(unittest.TestCase):
    def test_routes_only_one_site_has_are_listed_and_archives_are_skipped(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            for name in ("old/index.html", "old/guide.html", "old/cli/index.html", "old/0.4.0/index.html", "old/a.txt",
                         "new/index.html", "new/guide/index.html", "new/lib/x/index.html"):
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text("x", encoding="utf-8")
            done = subprocess.run(["node", str(TOOL), "--old-root", str(root / "old"), "--new-root", str(root / "new"), "--out", str(root / "out")],
                                  capture_output=True, text=True)
            routes = json.loads((root / "out/routes.json").read_text())
            self.assertEqual(routes["both"], 2)
            self.assertEqual(routes["onlyOld"], ["/cli/"])
            self.assertEqual(routes["onlyNew"], ["/lib/x/"])
            self.assertEqual(done.returncode, 0)  # Routes only one site has are information.
            strict = subprocess.run(["node", str(TOOL), "--old-root", str(root / "old"), "--new-root", str(root / "new"), "--out", str(root / "out"), "--strict-routes", "1"],
                                    capture_output=True, text=True)
            self.assertEqual(strict.returncode, 1)

    def test_screenshots_need_a_browser_and_say_so(self):
        with TemporaryDirectory() as folder:
            done = subprocess.run(["node", str(TOOL), "--old", "http://127.0.0.1:1", "--new", "http://127.0.0.1:1", "--routes", "/", "--out", folder],
                                  capture_output=True, text=True, env={"PATH": "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin"})
            self.assertEqual(done.returncode, 2)


if __name__ == "__main__":
    unittest.main()
