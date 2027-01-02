"""The install script that tools/fresh_install.py runs."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import catalogue
import dist
import fresh_install

ROOT = fresh_install.ROOT
NEWER = "catalog/999999.1"


def pinned(name, folder, tag, digest):
    with mock.patch.object(catalogue, "load_pin", return_value={"tag": tag, "sha256": digest}), \
            mock.patch("builtins.print") as said:
        return fresh_install.install_script(name, folder), said


class Pins(unittest.TestCase):
    def test_the_script_of_the_checkout_runs_as_it_is_while_the_tags_agree(self):
        files = {name: (ROOT / name).read_text(encoding="utf-8") for name in ("install.sh", "install.ps1")}
        stable = "-" not in dist.VERSION
        before = fresh_install.cut_release.catalogue_pins(dict(files), stable, NEWER, "a" * 64)
        with tempfile.TemporaryDirectory() as work:
            for name in files:
                script, said = pinned(name, Path(work), before[name], "a" * 64)
                self.assertEqual(script, ROOT / name)
                said.assert_not_called()

    def test_a_raised_catalogue_runs_a_copy_with_the_pins_of_the_next_release(self):
        with tempfile.TemporaryDirectory() as work:
            for name in ("install.sh", "install.ps1"):
                script, said = pinned(name, Path(work), NEWER, "b" * 64)
                self.assertEqual(script, Path(work) / name)
                text = script.read_text(encoding="utf-8")
                self.assertIn(NEWER, text)
                self.assertIn("b" * 64, text)
                self.assertIn(NEWER, said.call_args.args[0])

    def test_a_release_commit_runs_its_own_scripts(self):
        with tempfile.TemporaryDirectory() as work, \
                mock.patch.object(catalogue, "load_pin", return_value={"tag": NEWER, "sha256": "a" * 64}):
            for name in ("install.sh", "install.ps1"):
                self.assertEqual(fresh_install.install_script(name, Path(work), release=True), ROOT / name)

    @unittest.skipUnless(sys.platform == "linux", "runs install.sh")
    def test_a_catalogue_that_is_not_the_named_one_stops_the_copy(self):
        with tempfile.TemporaryDirectory() as work:
            work = Path(work)
            files, libraries = work / "files", work / "files/libraries"
            libraries.mkdir(parents=True)
            mark = work / "setup-ran"
            setup = f"#!/bin/sh\n: > '{mark}'\n".encode()
            sums = ""
            for cpu in ("x64", "arm64"):
                name = f"kscript-setup-linux-{cpu}-dev"
                (files / name).write_bytes(setup)
                sums += f"{hashlib.sha256(setup).hexdigest()}  {name}\n"
            (files / "SHA256SUMS").write_text(sums)
            sums = ""
            for name in ("kscript-libraries-v1.json", "kscript-ide.vsix"):
                (libraries / name).write_text("{}")
                sums += f"{hashlib.sha256(b'{}').hexdigest()}  {name}\n"
            (libraries / "SHA256SUMS").write_text(sums)
            for digest, installs in ((hashlib.sha256(b"{}").hexdigest(), True), ("c" * 64, False)):
                mark.unlink(missing_ok=True)
                script, _ = pinned("install.sh", work, NEWER, digest)
                command = ["/bin/sh", str(script), "--developer", "--root", str(work / "root"),
                           "--no-modify-path", *(["--rc"] if "-" in dist.VERSION else [])]
                plan = {"command": command, "folder": str(files), "downgrade": False, "env": {}}
                done = subprocess.run([sys.executable, "-B", str(ROOT / "tests/support/releases.py"),
                                       json.dumps(plan)], check=True, capture_output=True, text=True)
                seen = json.loads(done.stdout)
                self.assertEqual(mark.exists(), installs, seen)
                self.assertEqual("does not match" in seen["output"], not installs, seen)


if __name__ == "__main__":
    unittest.main()
