"""CI downloads can accelerate installs but cannot supply trusted metadata."""
import hashlib
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("ci_apt", ROOT / ".github/actions/apt/install.py")
apt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(apt)


class AptChecks(unittest.TestCase):
    def test_restore_only_exact_hash_and_regular_file(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(subprocess, "run") as run:
            cache = Path(directory)
            name = "valgrind_1%3a3.22_amd64.deb"
            metadata = "SHA256: " + hashlib.sha256(b"valid").hexdigest()
            (cache / name).write_bytes(b"wrong")
            apt.restore(cache, name, metadata)
            (cache / "link").symlink_to(name)
            (cache / name).write_bytes(b"valid")
            apt.restore(cache, "link", metadata)
            run.assert_not_called()
            apt.restore(cache, name, metadata)
            self.assertEqual(run.call_args.kwargs["input"], b"valid")
            self.assertEqual(run.call_args.args[0][-1], str(apt.ARCHIVES / name))

    def test_only_dependencies_in_apt_plan(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(subprocess, "run"), \
                patch.object(subprocess, "check_output") as read:
            cache = Path(directory)
            name = "valgrind_1%3a3.22_amd64.deb"
            (cache / name).write_bytes(b"wrong")
            (cache / "extra.deb").write_bytes(b"extra")
            read.side_effect = [f"'https://mirror/file' {name} 5 MD5Sum:ignored\n", "SHA256: wrong"]
            apt.download("valgrind", cache)
            self.assertEqual(read.call_count, 2)
            self.assertEqual(read.call_args.args[0], ["apt-cache", "show", "valgrind:amd64=1:3.22"])

    def test_valgrind_survives_refresh_after_a_dependency_404(self):
        # APT does not list completed downloads again in the retry plan.
        package = "valgrind_1%3a3.22.0-0ubuntu3_amd64.deb"
        old = "libc6-dbg_2.39-0ubuntu8.12_amd64.deb"
        new = "libc6-dbg_2.39-0ubuntu8.14_amd64.deb"
        with tempfile.TemporaryDirectory() as directory, patch.object(subprocess, "run") as run, \
                patch.object(subprocess, "check_output") as read, patch.object(apt, "ARCHIVES", Path(directory)):
            cache = Path(directory) / "cache"
            read.side_effect = [f"'mirror' {package} 5 MD5Sum:x\n'mirror' {old} 5 MD5Sum:x\n",
                                f"'mirror' {new} 5 MD5Sum:x\n"]
            run.side_effect = [subprocess.CalledProcessError(100, "apt-get"), None]
            (apt.ARCHIVES / package).write_bytes(b"valid")
            (apt.ARCHIVES / "unrelated.deb").write_bytes(b"other")
            with self.assertRaises(subprocess.CalledProcessError):
                apt.download("valgrind", cache)
            (apt.ARCHIVES / new).write_bytes(b"debug")
            apt.download("valgrind", cache, refreshed=True)
            self.assertCountEqual([item.name for item in cache.iterdir()], [package, new])
            self.assertEqual((cache / package).read_bytes(), b"valid")

    def test_superseded_redis_download_refreshes_before_fetch(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(subprocess, "run") as run, \
                patch.object(subprocess, "check_output") as read:
            cache = Path(directory)
            (cache / "redis-server_5%3a7.0.15-6_amd64.deb").write_bytes(b"untrusted")
            read.return_value = "'https://mirror/old' redis-server_5%3a7.0.15-5_amd64.deb 5 MD5Sum:ignored\n"
            with self.assertRaises(OSError):
                apt.download("redis-server", cache)
            run.assert_not_called()
            apt.download("redis-server", cache, refreshed=True)
            self.assertEqual(run.call_count, 1)
            self.assertIn("--download-only", run.call_args.args[0])

    def test_cold_image_and_broken_cache_install_via_apt(self):
        with patch.dict(os.environ, RUNNER_TEMP="/tmp"), patch.object(apt, "noble_x64", return_value=False), \
                patch.object(apt, "download", side_effect=OSError), \
                patch.object(subprocess, "run") as run:
            apt.install("redis-server")
            self.assertIn("update", run.call_args_list[0].args[0])
            self.assertEqual(run.call_args.args[0], ["sudo", "apt-get", "install", "-y",
                                                    "--no-install-recommends", "redis-server"])
            with self.assertRaises(ValueError):
                apt.install("invalid")

    def test_noble_refresh_uses_only_signed_ubuntu_indexes(self):
        for package in ("redis-server", "valgrind"):
            with self.subTest(package=package):
                self.check_noble_refresh(package)

    def check_noble_refresh(self, package):
        with patch.dict(os.environ, RUNNER_TEMP="/tmp"), patch.object(apt, "noble_x64", return_value=True), \
                patch.object(subprocess, "check_output", return_value="/run/ci-apt-123.list\n"), \
                patch.object(subprocess, "run") as run, patch.object(apt, "download", side_effect=[OSError, None]) as fetch:
            apt.install(package)
            self.assertEqual(fetch.call_args.args[0], package)
            source = run.call_args_list[0].kwargs["input"]
            self.assertIn("https://archive.ubuntu.com/ubuntu noble-updates", source)
            self.assertIn("https://security.ubuntu.com/ubuntu noble-security", source)
            self.assertEqual(source.count("signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg"), 3)
            self.assertNotIn("trusted=", source)
            options = fetch.call_args.kwargs["options"]
            self.assertIn("Dir::Etc::sourcelist=/run/ci-apt-123.list", options)
            self.assertIn("Dir::Etc::sourceparts=-", options)
            for verb in ("update", "install"):
                command, = [c.args[0] for c in run.call_args_list if verb in c.args[0]]
                self.assertIn("Dir::Etc::sourcelist=/run/ci-apt-123.list", command)
            self.assertEqual(command[-1], package)

    def test_failed_direct_refresh_retries_original_mirror(self):
        with patch.dict(os.environ, RUNNER_TEMP="/tmp"), patch.object(apt, "noble_x64", return_value=True), \
                patch.object(subprocess, "check_output", return_value="/run/ci-apt-123.list\n"), \
                patch.object(subprocess, "run") as run, patch.object(apt, "download", side_effect=[OSError, OSError, None]):
            apt.install("redis-server")
            self.assertEqual(sum("update" in c.args[0] for c in run.call_args_list), 2)
            self.assertIn(["sudo", "unlink", "/run/ci-apt-123.list"], [c.args[0] for c in run.call_args_list])
            self.assertNotIn("Dir::Etc::sourceparts=-", run.call_args.args[0])

    def test_both_profiler_jobs_use_their_checkout(self):
        workflow = "".join((ROOT / ".github/workflows" / file).read_text()
                           for file in ("ci-package-x64.yml", "ci-benchmarks.yml"))
        for directory in (".", "./candidate"):
            self.assertIn(f"uses: {directory}/.github/actions/apt\n        with:\n          package: valgrind", workflow)

    def test_new_redis_install_leaves_port_for_container_tests(self):
        action = (ROOT / ".github/actions/apt/action.yml").read_text()
        install = action.split('if ! command -v "$PACKAGE"', 2)[2]
        self.assertIn('if [[ "$PACKAGE" == redis-server ]]; then', install)
        self.assertLess(install.index("install.py"), install.index("sudo systemctl stop redis-server"))
