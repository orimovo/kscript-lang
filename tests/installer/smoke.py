"""Exercise this host's two release ZIPs without network access or a build toolchain."""
import argparse
from contextlib import redirect_stdout
from hashlib import sha256
from io import BytesIO, StringIO
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile, ZipInfo

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO))
import install

RELEASE = "https://github.com/orimovo/kscript-lang/releases/download/v0.1.0/"
EXE = ".exe" if os.name == "nt" else ""
DIST = REPO / "target/dist"


def manifest(assets):
    return "".join(f"{sha256(data).hexdigest()}  {name}\n"
                   for name, data in assets.items()).encode("ascii")


class InstallSmoke(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dev = install.archive_name(False)
        cls.prod = install.archive_name(True)
        cls.assets = {name: (DIST / name).read_bytes() for name in (cls.dev, cls.prod)}

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="kscript smoke ")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.root = self.home / ".kscript"
        empty = self.home / "empty"
        empty.mkdir()
        env = patch.dict(os.environ, PATH=str(empty), HOME=str(self.home), USERPROFILE=str(self.home))
        env.start()
        self.addCleanup(env.stop)
        for key in list(os.environ):
            if key.startswith("KSCRIPT_"):
                del os.environ[key]
        self.files = {**self.assets, "SHA256SUMS": manifest(self.assets)}
        self.downloads = []

        def fixture(url, timeout):
            self.assertTrue(url.startswith(RELEASE), url)
            name = url[len(RELEASE):]
            self.downloads.append(name)
            return BytesIO(self.files[name])

        offline = patch("urllib.request.OpenerDirector.open", side_effect=fixture)
        offline.start()
        self.addCleanup(offline.stop)

    def install(self, *args):
        self.downloads.clear()
        with patch.object(sys, "argv", ["install.py", *map(str, args)]), redirect_stdout(StringIO()) as log:
            install.main()
        expected = self.prod if "--production" in args else self.dev
        self.assertEqual(self.downloads, ["SHA256SUMS", expected])
        self.assertIn("$env:Path" if os.name == "nt" else "export PATH=", log.getvalue())

    def check_install(self, root, *, production=False):
        bin_dir = root / "bin"
        files = {"kscript" + EXE, ".kscript-install"}
        if not production:
            files.add("kscript-fmt" + EXE)
        self.assertEqual({p.name for p in bin_dir.iterdir()}, files)
        # Windows resolves the command against the parent process PATH.
        with patch.dict(os.environ, PATH=str(bin_dir)):
            def invoke(*args):
                self.assertEqual(Path(shutil.which(args[0])), bin_dir / (args[0] + EXE))
                return subprocess.check_output(args, cwd=self.home, timeout=15).decode("utf-8").strip()

            self.assertEqual(invoke("kscript", "--version"), "kscript 0.1.0")
            info = json.loads(invoke("kscript", "context"))["result"]
            self.assertIs(info["host"], not production)
            for tool, flag in (("mcp", "linked"), ("lsp", "linked"), ("fmt", "dispatch")):
                self.assertIs(info["toolLibraries"]["kscript/" + tool][flag], not production)
            (self.home / "hello.kscript").write_text("echo 21+21", encoding="utf-8")
            self.assertEqual(invoke("kscript", "hello.kscript"), "42")
            self.assertEqual(json.loads(invoke("kscript", "run", "hello.kscript"))["result"]["output"], "42")
            if not production:
                shutil.copyfile(REPO / "examples/starter/kscript.json", root / "kscript.json")
                invoke("kscript", "lib", "get", "--global")
                self.assertTrue((root / "kscript.libs.lock").is_file())
                direct = json.loads(invoke("kscript-fmt", "hello.kscript"))
                wrapper = json.loads(invoke("kscript", "fmt", "hello.kscript", "--env", "dev"))
                self.assertEqual(direct, wrapper)
                self.assertEqual(wrapper["result"]["formatted"], "echo 21 + 21")

    def test_install_and_change_profile(self):
        self.install()
        self.check_install(self.root)
        lock = self.root / "kscript.libs.lock"
        original = lock.read_bytes()
        self.install("--production")
        self.assertEqual(lock.read_bytes(), original)
        self.check_install(self.root, production=True)
        self.install()
        self.check_install(self.root)
        custom = self.home / "custom root"
        self.install("--root", custom)
        self.check_install(custom)

    def test_unmanaged_directory(self):
        directory = self.root / "bin"
        directory.mkdir(parents=True)
        existing = directory / ("kscript" + EXE)
        existing.write_bytes(b"unmanaged")
        with self.assertRaisesRegex(ValueError, "unmanaged"):
            self.install()
        self.assertEqual(existing.read_bytes(), b"unmanaged")
        self.assertEqual(self.downloads, [])

    def test_failed_upgrade_keeps_cli_and_formatter(self):
        self.install()
        self.files[self.prod] += b"tamper"
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            self.install("--production")
        self.files[self.prod] = self.assets[self.prod]
        self.files["SHA256SUMS"] *= 2
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            self.install("--production")
        # A valid checksum alone cannot authorise the wrong build profile.
        with ZipFile(BytesIO(self.assets[self.dev])) as dev:
            cli = dev.read("kscript" + EXE)
        for name, mode, message in (
            ("../kscript" + EXE, stat.S_IFREG, "archive"),
            ("kscript" + EXE, stat.S_IFLNK, "archive"),
            ("kscript" + EXE, stat.S_IFREG, "profile"),
        ):
            with self.subTest(name=name, mode=mode):
                buffer = BytesIO()
                with ZipFile(buffer, "w") as archive:
                    info = ZipInfo(name)
                    info.external_attr = (mode | 0o755) << 16
                    archive.writestr(info, cli)
                self.files[self.prod] = buffer.getvalue()
                self.files["SHA256SUMS"] = manifest({self.prod: self.files[self.prod]})
                with self.assertRaisesRegex(ValueError, message):
                    self.install("--production")
        self.check_install(self.root)

    def test_rename_failure_restores_previous_install(self):
        self.install()
        rename = Path.rename

        def fail_stage(path, target):
            if path.name == "bin" and target == self.root / "bin":
                raise PermissionError("busy installation")
            return rename(path, target)

        with patch.object(Path, "rename", fail_stage), self.assertRaisesRegex(PermissionError, "busy"):
            self.install("--production")
        self.check_install(self.root)

    def test_wrong_formatter_cannot_replace_an_install(self):
        self.install("--production")
        with ZipFile(BytesIO(self.assets[self.dev])) as dev:
            cli = dev.read("kscript" + EXE)
            buffer = BytesIO()
            with ZipFile(buffer, "w") as archive:
                for entry in dev.infolist():
                    archive.writestr(entry, cli)
        self.files[self.dev] = buffer.getvalue()
        self.files["SHA256SUMS"] = manifest({self.dev: self.files[self.dev]})
        with self.assertRaisesRegex(ValueError, "formatter"):
            self.install()
        self.check_install(self.root, production=True)

    def test_platform_selection(self):
        for system, os_name in (("Linux", "linux"), ("Darwin", "macos"), ("Windows", "windows")):
            for machine, cpu in (("AMD64", "x64"), ("x86_64", "x64"), ("aarch64", "arm64"), ("ARM64", "arm64")):
                with patch("platform.system", return_value=system), patch("platform.machine", return_value=machine):
                    self.assertEqual(install.archive_name(False), f"kscript-{os_name}-{cpu}-dev.zip")
                    self.assertEqual(install.archive_name(True), f"kscript-{os_name}-{cpu}-prod.zip")
        with patch("platform.machine", return_value="i386"), self.assertRaisesRegex(ValueError, "Unsupported"):
            self.install()
        self.assertEqual(self.downloads, [])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=DIST, help="Directory containing both host ZIPs")
    DIST = parser.parse_args().dist.resolve()
    unittest.main(argv=[sys.argv[0]], verbosity=2)
