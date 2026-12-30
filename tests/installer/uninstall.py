"""Offline removal checks. Never change a real startup file or registry key."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools"))
import dist

DIST = None
POWERSHELL = "powershell.exe" if os.name == "nt" else None
OPEN_KEY = "[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)"
FAKE_KEY = r"""[PSCustomObject]@{}
        $env:Path = "$bin;process"
        $key | Add-Member ScriptMethod GetValue {
            if ($args[2] -ne 'DoNotExpandEnvironmentNames') { throw 'Expanded registry entries' }
            return $env:MOCK_PATH
        }
        $key | Add-Member ScriptMethod GetValueKind { return [Microsoft.Win32.RegistryValueKind]::ExpandString }
        $key | Add-Member ScriptMethod SetValue {
            if ($args[0] -ne 'Path' -or $args[2] -ne 'ExpandString') { throw 'Changed registry type' }
            Write-Output "User PATH [$($args[1])]"
        }
        $key | Add-Member ScriptMethod Dispose {}
"""


def snippet(name):
    source = (REPO / "tools/setup/path.rs").read_text()
    line = re.search(rf'const {name}: &str =\s*r#"(.*?)"#;', source)[1]
    return f"\n# KScript\n{line}\n".encode()


class Uninstall(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="kscript remove ")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.root = self.home / ".kscript"
        self.bin = self.root / "bin"
        self.marker = self.bin / ".kscript-install"
        self.cli = self.bin / ("kscript.exe" if POWERSHELL else "kscript")
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("KSCRIPT_", "XDG_"))
                    and k not in {"ZDOTDIR", "BASH_ENV", "ENV", "HISTFILE"}}
        self.env.update(HOME=str(self.home), USERPROFILE=str(self.home), SHELL="/bin/sh",
                        MOCK_PATH=str(self.bin) + ";keep", POWERSHELL_TELEMETRY_OPTOUT="1")
        if POWERSHELL:
            self.root_flag = "-Root"
            self.skip_flag = "-NoModifyPath"
            script = (REPO / "uninstall.ps1").read_text()
            self.assertEqual(script.count(OPEN_KEY), 1)
            script = script.replace(OPEN_KEY, FAKE_KEY)
            self.assertNotIn("::CurrentUser", script)
            self.script = self.home / "test.ps1"
            self.script.write_text(script + '\nWrite-Output "Process PATH [$env:Path]"\n')
        else:
            self.root_flag = "--root"
            self.skip_flag = "--no-modify-path"
            self.script = REPO / "uninstall.sh"

    def invoke(self, *args, ok=True, stdin=None):
        result = subprocess.run(args, cwd=self.home, env=self.env, timeout=30,
                                capture_output=True, input=stdin)
        self.assertEqual(result.returncode == 0, ok, result)
        return result.stdout

    def remove(self, *args, ok=True):
        if POWERSHELL:
            return self.invoke(POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy",
                               "Bypass", "-File", self.script, *args, ok=ok)
        return self.invoke("/bin/sh", "-s", "--", *args, ok=ok, stdin=self.script.read_bytes())

    def install(self, production=False):
        self.bin.mkdir(parents=True, exist_ok=True)
        self.marker.write_bytes(b"0.1.5\n")
        self.cli.write_bytes(b"managed CLI")
        if not production:
            formatter = "kscript-fmt.exe" if POWERSHELL else "kscript-fmt"
            styles = "kscript-css.exe" if POWERSHELL else "kscript-css"
            services = "kscript-services.exe" if POWERSHELL else "kscript-services"
            for name in (formatter, styles, services, dist.CATALOG.name, dist.VSIX):
                (self.bin / name).write_bytes(b"managed asset")

    def test_both_profiles_and_repeat_removal(self):
        self.remove()
        self.assertFalse(self.root.exists())
        for production in (True, False):
            if DIST:
                name = dist.archive_name(production).replace("kscript-", "kscript-setup-")
                setup = DIST / (name.removesuffix(".zip") + dist.EXE)
                # Never let setup call the runner's real user registry.
                self.invoke(setup, *(["--root", self.root] if POWERSHELL else []))
                self.assertTrue(self.cli.exists())
                if not POWERSHELL:
                    self.assertEqual((self.home / ".profile").read_bytes(), snippet("POSIX"))
            else:
                self.install(production)
            self.remove()
            self.assertFalse(self.bin.exists())
            if DIST and not POWERSHELL:
                self.assertEqual((self.home / ".profile").read_bytes(), b"")
            self.remove()

    def test_kept_versions_go_with_it(self):
        self.install()
        versions = self.root / "versions"
        kept = versions / "0.2.0" / "bin"
        kept.mkdir(parents=True)
        (kept / ".kscript-install").write_bytes(b"0.2.0\n")
        (kept / self.cli.name).write_bytes(b"managed CLI")
        (versions / "default").write_bytes(b"0.2.0\n")
        other = versions / "mine" / "bin"
        other.mkdir(parents=True)
        (other / self.cli.name).write_bytes(b"not ours")
        tools = versions / "0.2.0" / "kscript.json"
        tools.write_bytes(b"user data")
        # Left by an install or a removal that was stopped.
        stopped = [versions / name for name in (".0.3.0.71.tmp", ".0.3.0-rc.1.72.gone")]
        for folder in stopped:
            (folder / "bin").mkdir(parents=True)
            (folder / "bin" / self.cli.name).write_bytes(b"managed CLI")
        (versions / ".default.73.tmp").write_bytes(b"0.3.0\n")
        own = versions / ".notes.tmp"
        own.write_bytes(b"not ours")
        # A linked folder is left alone, with what it points at.
        elsewhere = self.home / "elsewhere"
        (elsewhere / "bin").mkdir(parents=True)
        (elsewhere / "bin" / ".kscript-install").write_bytes(b"0.4.0\n")
        (elsewhere / "bin" / self.cli.name).write_bytes(b"linked")
        linked = versions / "0.4.0"
        if POWERSHELL and os.name == "nt":
            subprocess.run(["cmd", "/c", "mklink", "/J", str(linked), str(elsewhere)], check=True)
        else:
            linked.symlink_to(elsewhere, target_is_directory=True)
        self.remove()
        self.assertFalse(any(folder.exists() for folder in stopped))
        self.assertFalse((versions / ".default.73.tmp").exists())
        self.assertEqual(own.read_bytes(), b"not ours")
        self.assertEqual((elsewhere / "bin" / self.cli.name).read_bytes(), b"linked")
        self.assertFalse(self.marker.exists())
        self.assertFalse(kept.exists())
        self.assertFalse((versions / "default").exists())
        self.assertEqual(tools.read_bytes(), b"user data")
        self.assertEqual((other / self.cli.name).read_bytes(), b"not ours")

    def test_preserve_user_files_and_settings(self):
        self.install()
        keep = [self.root / "kscript.json", self.bin / "extra" / "kscript", self.bin / ".other"]
        for file in keep:
            file.parent.mkdir(exist_ok=True)
            file.write_bytes(b"user data")
        self.remove()
        self.remove()
        self.assertFalse(self.marker.exists())
        self.assertFalse(self.cli.exists())
        self.assertEqual({p.name for p in self.bin.iterdir()}, {"extra", ".other"})
        for file in keep:
            self.assertEqual(file.read_bytes(), b"user data")

    def test_removal_names_what_it_leaves(self):
        self.install()
        foreign = self.bin / "my-tool"
        foreign.write_bytes(b"not ours")
        other = self.home / "outside"
        other.mkdir()
        beside = self.bin / "beside"
        if os.name == "nt":
            self.invoke("cmd.exe", "/d", "/c", "mklink", "/J", beside, other)
        else:
            beside.symlink_to(other)
        output = self.remove()
        for file in (foreign, beside):
            self.assertIn(file.name.encode(), output)
        self.assertEqual(foreign.read_bytes(), b"not ours")
        self.assertEqual({p.name for p in self.bin.iterdir()}, {foreign.name, beside.name})
        self.assertTrue(other.is_dir())
        # With the marker gone the folder is not ours, so nothing is listed or touched.
        self.assertNotIn(foreign.name.encode(), self.remove())
        self.assertTrue(foreign.exists())

    def test_production_removal_keeps_services_of_their_own(self):
        self.install(production=True)
        own = self.bin / ("kscript-services.exe" if POWERSHELL else "kscript-services")
        own.write_bytes(b"not ours")
        self.remove()
        self.assertEqual(own.read_bytes(), b"not ours")

    def test_of_the_fetched_releases_only_what_kscript_wrote_goes(self):
        ours = ("kscript-registry-v1.json", "kscript-registry-v1.sig", "kscript-rights-v1.json",
                "kscript-rights-v2.json", "kscript-withdrawn-v1.json", "kscript-packages-v1.json",
                "kscript-services-linux-x64", "kscript-services-windows-x64.exe",
                ".new-kscript-services-macos-arm64-7")
        releases = ("12.1", ".new-7-0", ".old-11.1~7-1")

        def write(path):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("x")

        self.install()
        registry = self.root / "registry"
        for release in releases:
            for name in ours:
                write(registry / release / name)
        self.remove(self.root_flag, str(self.root), self.skip_flag)
        self.assertFalse(registry.exists())

        # A custom root can be a folder that holds other things.
        self.install()
        for release in releases:
            write(registry / release / ours[0])
        others = [registry / "mine/data", registry / "notes.1/kscript-registry-v1.json",
                  registry / "13.1/mine", registry / "mine.txt", registry / "14.1/sub/data"]
        for path in others:
            write(path)
        write(registry / "13.1" / ours[0])
        self.remove(self.root_flag, str(self.root), self.skip_flag)
        for path in others:
            self.assertEqual(path.read_text(), "x", path)
        for release in releases:
            self.assertFalse((registry / release).exists(), release)
        self.assertFalse((registry / "13.1" / ours[0]).exists())

    def test_custom_root_and_path_opt_out(self):
        profile = self.home / ".profile"
        profile.write_bytes(snippet("POSIX"))
        self.install()
        custom = self.home / "custom [1] ' $(echo unsafe)"
        self.root.rename(custom)
        self.install()
        relative = "." + os.sep + custom.name
        self.assertNotIn(b"User PATH", self.remove(self.root_flag, relative))
        self.assertFalse((custom / "bin").exists())
        self.assertTrue(self.cli.exists())
        self.assertNotIn(b"User PATH", self.remove(self.skip_flag))
        self.assertFalse(self.bin.exists())
        self.assertEqual(profile.read_bytes(), snippet("POSIX"))

    def test_reject_bad_roots_and_options(self):
        self.install()
        for args in [(self.root_flag,), (self.root_flag, self.home),
                     (self.root_flag, self.home / ".." / self.home.name / ".kscript"),
                     (self.root_flag, self.home.anchor), ("-Unknown",)]:
            self.remove(*args, ok=False)
            self.assertTrue(self.cli.exists())

    def test_reject_home_with_trailing_separator(self):
        self.env.update(HOME=str(self.home) + os.sep, USERPROFILE=str(self.home) + os.sep)
        self.remove(self.root_flag, self.home, ok=False)

    def test_interrupted_setup(self):
        self.install()
        backup = self.root / ".kscript-setup" / "previous"
        backup.mkdir(parents=True)
        self.remove(ok=False)
        self.assertTrue(backup.exists())
        self.assertTrue(self.cli.exists())

    def test_prerelease_markers(self):
        for stage in ("alpha", "beta", "rc"):
            self.install()
            self.marker.write_bytes(f"0.1.6-{stage}.1\n".encode())
            self.remove()
            self.assertFalse(self.cli.exists())
            self.assertFalse(self.marker.exists())

    def test_reject_unmanaged_and_corrupt_markers(self):
        self.install()
        self.marker.unlink()
        self.remove(ok=False)
        for value in (b"", b"0.1.6-rc.1.0\n", b"0.1.6-rc.x\n", b"0.1.6-rc\n", b"not a marker\n", b"0.1.5\nextra\n", b"0.1.\x005\n", b"1" * 100 + b".0.1\n"):
            self.marker.write_bytes(value)
            self.remove(ok=False)
            self.assertEqual(self.marker.read_bytes(), value)
            self.assertEqual(self.cli.read_bytes(), b"managed CLI")

    def test_validate_all_files_before_removing_any(self):
        self.install()
        bad = self.bin / dist.VSIX
        bad.unlink()
        bad.mkdir()
        self.remove(ok=False)
        self.assertTrue(self.cli.exists())
        self.assertTrue(self.marker.exists())

    def test_linked_directories(self):
        self.install()
        for directory in (self.root, self.bin):
            other = self.home / "linked"
            directory.rename(other)
            if os.name == "nt":
                self.invoke("cmd.exe", "/d", "/c", "mklink", "/J", directory, other)
            else:
                directory.symlink_to(other)
            self.remove(ok=False)
            self.assertTrue(self.cli.exists())
            if os.name == "nt":
                directory.rmdir()
            else:
                directory.unlink()
            other.rename(directory)

    @unittest.skipIf(os.name == "nt", "Creating file symlinks on Windows requires extra privileges")
    def test_linked_files_and_ancestor(self):
        self.install()
        alias = self.home / "alias"
        alias.symlink_to(self.home)
        self.remove(self.root_flag, alias / ".kscript", ok=False)
        for file in (self.marker, self.cli, self.bin / dist.VSIX):
            other = self.home / "other"
            file.rename(other)
            file.symlink_to(other)
            self.remove(ok=False)
            self.assertTrue(file.is_symlink())
            self.assertTrue(self.cli.exists())
            file.unlink()
            other.rename(file)

    def test_default_path(self):
        self.install()
        if POWERSHELL:
            keep = r'%USERPROFILE%\tools;;"D:\old";%USERPROFILE%\.kscript\bin'
            self.env.update(MOCK_PATH=f"before;{str(self.bin).upper()};{keep}")
            output = self.remove()
            self.assertIn(f"User PATH [before;{keep}]".encode(), output)
            self.assertIn(b"Process PATH [process]", output)
            return
        self.env.update(ZDOTDIR=str(self.home / "zsh"), XDG_CONFIG_HOME=str(self.home / "config"))
        names = (".profile", ".bashrc", ".bash_profile", ".bash_login", "zsh/.zshrc", "zsh/.zprofile",
                 "config/fish/conf.d/kscript.fish")
        for name in names:
            file = self.home / name
            file.parent.mkdir(parents=True, exist_ok=True)
            block = snippet("FISH" if name.endswith(".fish") else "POSIX")
            file.write_bytes(b"# keep \xc3\xa9\n" + block + b"echo last")
            file.chmod(0o640)
        manual = self.home / ".zshrc"
        manual.write_bytes(snippet("POSIX").replace(b"# KScript", b"# user"))
        linked = self.home / "outside"
        linked.write_bytes(snippet("POSIX"))
        (self.home / ".zprofile").symlink_to(linked)
        self.remove()
        for name in names:
            file = self.home / name
            self.assertEqual(file.read_bytes(), b"# keep \xc3\xa9\necho last")
            self.assertEqual(file.stat().st_mode & 0o777, 0o640)
        self.assertEqual(linked.read_bytes(), snippet("POSIX"))
        self.assertIn(b".kscript/bin", manual.read_bytes())

    def test_path_safety(self):
        self.install()
        if POWERSHELL:
            self.env["MOCK_PATH"] = r'%USERPROFILE%\.kscript\bin;' + str(self.bin) + "-other"
            self.assertNotIn(b"User PATH", self.remove())
            return
        block = snippet("POSIX")
        profile = self.home / ".profile"
        profile.write_bytes(b"echo before" + block + b"echo after")
        hardlink = self.home / ".bashrc"
        hardlink.write_bytes(block)
        os.link(hardlink, self.home / "other")
        unsafe = self.home / ".zshrc"
        unsafe.write_bytes(b"binary\x00data" + block)
        self.remove()
        self.assertEqual(profile.read_bytes(), b"echo before\necho after")
        self.assertEqual(hardlink.read_bytes(), block)
        self.assertEqual(unsafe.read_bytes(), b"binary\x00data" + block)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(add_help=False)
    parser.add_argument("--dist", type=Path, help="Verify actual installers from a packaged release")
    parser.add_argument("--powershell", action="store_true", help="Exercise PowerShell with pwsh on Unix")
    options, rest = parser.parse_known_args()
    if options.powershell and os.name != "nt":
        if options.dist:
            parser.error("Windows release assets require Windows")
        POWERSHELL = shutil.which("pwsh")
        if not POWERSHELL:
            parser.error("pwsh is required for --powershell")
    if options.dist:
        DIST = options.dist.resolve()
    unittest.main(argv=[sys.argv[0], *rest])
