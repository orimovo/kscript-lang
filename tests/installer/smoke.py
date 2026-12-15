"""Exercise install.py against the local candidate on Linux, macOS and Windows."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

REPO = Path(__file__).resolve().parents[2]
INSTALLER = REPO / "install.py"
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""


def mirror(path):
    # Include the candidate's local edits. Never require a published installer or a GitHub token.
    for name in ("src", "libraries", "examples/starter"):
        shutil.copytree(REPO / name, path / name)
    for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "install.py"):
        shutil.copyfile(REPO / name, path / name)

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=path, text=True).strip()

    git("init", "--quiet", "--initial-branch=main")
    git("add", ".")
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.com",
        "commit", "--quiet", "-m", "Local installer smoke fixture")
    os.environ.update(
        GIT_CONFIG_COUNT="1",
        GIT_CONFIG_KEY_0=f"url.{path.as_uri()}.insteadOf",
        GIT_CONFIG_VALUE_0="https://github.com/orimovo/kscript-lang.git",
        GIT_ALLOW_PROTOCOL="file",
    )
    return git("rev-parse", "HEAD")


class InstallSmoke(unittest.TestCase):
    def invoke(self, *args, stdin=None, status=0):
        proc = subprocess.run(args, cwd=self.home, input=stdin, capture_output=True, timeout=300)
        self.assertEqual(proc.returncode, status, f"{args!r}\n{proc.stdout!r}\n{proc.stderr!r}")
        return (proc.stdout if status == 0 else proc.stderr).decode("utf-8")

    def install(self, *args, remote=False, status=0):
        return self.invoke(sys.executable, "-B", "-" if remote else INSTALLER, *args,
                           stdin=INSTALLER.read_bytes() if remote else None, status=status)

    def check_install(self, root, output, production=False):
        bin_dir = root / "bin"
        self.assertIn(str(bin_dir), output)
        self.assertIn("$env:Path" if WINDOWS else "export PATH=", output)
        # Set the parent PATH too, since CreateProcess resolves executables before passing env.
        with patch.dict(os.environ, PATH=str(bin_dir) + os.pathsep + os.environ["PATH"]):
            self.assertEqual(Path(shutil.which("kscript-lang")), bin_dir / ("kscript-lang" + EXE))
            legacy_cmd = ("cmd.exe", "/d", "/c", "kscript") if WINDOWS else ("kscript",)
            self.assertEqual(self.invoke(*legacy_cmd).strip(), "legacy")
            info = json.loads(self.invoke("kscript-lang", "context"))["result"]
            self.assertIn(info["version"], self.invoke("kscript-lang", "--version"))
            tools = info["toolLibraries"]
            self.assertIs(tools["kscript/mcp"]["linked"], not production)
            self.assertIs(tools["kscript/fmt"]["dispatch"], not production)
            self.assertEqual((bin_dir / ("kscript-fmt" + EXE)).exists(), not production)
            result = json.loads(self.invoke("kscript-lang", "run", "hello.kscript"))
            self.assertEqual(result["result"]["output"], "42")
            self.assertEqual(self.invoke("kscript-lang", "hello.kscript").strip(), "42")
            if not production:
                # Global selection belongs to this installation, independent of ~/.kscript.
                shutil.copyfile(REPO / "examples/starter/kscript.json", root / "kscript.json")
                self.invoke("kscript-lang", "lib", "get", "--global")
                self.assertTrue((root / "kscript.libs.lock").is_file())
                direct = self.invoke("kscript-fmt", "hello.kscript")
                wrapper = self.invoke("kscript-lang", "fmt", "hello.kscript", "--env", "dev")
                self.assertEqual(json.loads(direct), json.loads(wrapper))
                self.assertEqual(json.loads(wrapper)["result"]["formatted"], "echo 21 + 21")
        self.assertEqual(self.legacy_files(), self.baseline)

    def legacy_files(self):
        return {path: path.read_bytes() for folder in self.legacy for path in folder.rglob("*")
                if path.is_file()}

    def test_install_and_upgrade(self):
        with tempfile.TemporaryDirectory(prefix="kscript smoke ") as temp, patch.dict(os.environ):
            self.home = Path(temp).resolve()
            for key in list(os.environ):
                if key.startswith(("GIT_", "KSCRIPT_")):
                    del os.environ[key]
            os.environ.setdefault("CARGO_HOME", str(Path.home() / ".cargo"))
            os.environ.setdefault("RUSTUP_HOME", str(Path.home() / ".rustup"))
            os.environ.setdefault("CARGO_TARGET_DIR", str(self.home / "target"))
            local = self.home / "Local"
            os.environ.update(HOME=str(self.home), USERPROFILE=str(self.home),
                              LOCALAPPDATA=str(local), PYTHONUTF8="1", GIT_CONFIG_NOSYSTEM="1")
            old = self.home / ".kscript"
            windows_old = local / "Programs/kscript"
            legacy_bin = windows_old if WINDOWS else old / "bin"
            self.legacy = (old, windows_old)
            legacy_bin.mkdir(parents=True)
            old.mkdir(exist_ok=True)
            (old / "kscript.json").write_text("legacy config", encoding="utf-8")
            legacy = legacy_bin / ("kscript.cmd" if WINDOWS else "kscript")
            legacy.write_text("@echo legacy\n" if WINDOWS else "#!/bin/sh\necho legacy\n",
                              encoding="ascii")
            legacy.chmod(0o755)
            self.baseline = self.legacy_files()
            os.environ.update(PATH=str(legacy_bin) + os.pathsep + os.environ["PATH"],
                              KSCRIPT_INSTALL=str(legacy_bin.parent if not WINDOWS else legacy_bin))
            (self.home / "hello.kscript").write_text("echo 21+21", encoding="utf-8")

            default = self.home / ".kscript-lang"
            self.check_install(default, self.install())
            self.check_install(default, self.install("--source", REPO))
            self.assertIn("separate", self.install("--root", old, status=1))
            self.assertIn("separate", self.install("--root", windows_old, status=1))
            self.assertIn("full 40-hex", self.install("--revision", "main", remote=True, status=2))
            other = self.home / "unmanaged"
            (other / "bin").mkdir(parents=True)
            existing = other / "bin" / ("kscript-fmt" + EXE)
            existing.write_bytes(b"unrelated formatter")
            self.assertIn("unmanaged files", self.install("--root", other, "--production", status=1))
            self.assertEqual(existing.read_bytes(), b"unrelated formatter")
            self.check_install(default, self.install("--production"), production=True)
            self.assertTrue((default / "kscript.libs.lock").is_file())

            fixture = self.home / "mirror"
            revision = mirror(fixture)
            custom = self.home / "custom installation"
            dev = self.install("--root", custom, remote=True)
            self.assertIn(revision, dev)
            self.check_install(custom, dev)
            # Drift in the local copy must neither change its lock nor damage the installed CLI.
            lock = fixture / "Cargo.lock"
            stale = re.sub(rb'(name = "kscript"\s+version = ")[^"]+', rb'\g<1>0.0.0-stale',
                           lock.read_bytes())
            lock.write_bytes(stale)
            error = self.install("--root", custom, "--source", fixture, "--production", status=1)
            self.assertIn("--locked", error)
            self.assertEqual(lock.read_bytes(), stale)
            self.check_install(custom, dev)
            output = self.install("--root", custom, "--revision", revision,
                                  "--production", remote=True)
            self.assertIn(revision, output)
            self.check_install(custom, output, production=True)


if __name__ == "__main__":
    unittest.main()
