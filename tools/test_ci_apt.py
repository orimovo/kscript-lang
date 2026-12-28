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
        with patch.dict(os.environ, RUNNER_TEMP="/tmp"), patch.object(apt, "download", side_effect=OSError), \
                patch.object(subprocess, "run") as run:
            apt.install("redis-server")
            self.assertIn("update", run.call_args_list[0].args[0])
            self.assertEqual(run.call_args.args[0], ["sudo", "apt-get", "install", "-y",
                                                    "--no-install-recommends", "redis-server"])
            with self.assertRaises(ValueError):
                apt.install("invalid")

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
