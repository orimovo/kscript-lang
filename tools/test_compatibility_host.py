import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compatibility_host as host  # noqa: E402


class CompatibilityHost(unittest.TestCase):
    def test_reuse_requires_approved_run_and_exact_hosted_receipt(self):
        sha = "a" * 40
        run = dict(id=17, path=".github/workflows/compatibility.yml", head_branch="main",
                   head_sha=sha, event="workflow_dispatch", status="completed", conclusion="success",
                   run_attempt=2, repository=dict(id=9), head_repository=dict(id=9))
        job = dict(name="ecosystem-host", id=41, run_id=17, run_attempt=2, head_sha=sha,
                   runner_group_id=0, runner_group_name="GitHub Actions", conclusion="success")
        source = dict(id=17, head_sha=sha, head_branch="main", repository_id=9, head_repository_id=9)
        item = dict(workflow_run=source, id=22, name="ecosystem-host-2", expired=False, size_in_bytes=100)
        base = dict(sha=sha)
        key = "b" * 64
        pages = {"actions/workflows/compatibility.yml/runs?branch=main&status=success&per_page=10":
                 dict(workflow_runs=[run]), f"compare/{sha}...refs%2Fheads%2Fmain?per_page=1":
                 dict(merge_base_commit=base), "actions/runs/17/attempts/2/jobs?per_page=100":
                 dict(jobs=[job]), "actions/artifacts/22": item}

        def get(path):
            if path == "actions/jobs/41/logs":
                return f"2026-12-29T08:39:42.123Z Compatibility {key} artifact 22\n".encode()
            return json.dumps(pages[path])

        def lookup():
            return host.artifact(host.previous(9, get), "ecosystem-host", "ecosystem-host-2", key, get)

        self.assertEqual(lookup(), item)
        for obj, field, value in ((run, "path", "other"), (run, "head_branch", "feature"),
                                  (run, "event", "pull_request"), (run, "conclusion", "failure"),
                                  (run, "head_repository", dict(id=10)), (base, "sha", "other"),
                                  (job, "name", "other"), (job, "runner_group_id", 2),
                                  (job, "run_attempt", 1), (job, "conclusion", "failure"),
                                  (source, "head_repository_id", 8), (item, "id", 23),
                                  (item, "expired", True), (item, "name", "old")):
            with self.subTest(field=field), patch.dict(obj, {field: value}), self.assertRaises((ValueError, StopIteration)):
                lookup()
        with self.assertRaises(ValueError):
            host.artifact(run, "ecosystem-host", "ecosystem-host-2", "c" * 64, get)

    def test_service_isolated_key_and_cargo_configuration(self):
        env = dict(RUNNER_OS="Linux", RUNNER_ARCH="X64", ImageVersion="v1", SERVICE_KEY="a" * 64)
        with patch.dict(os.environ, env), patch.object(host.profile, "identity", side_effect=lambda a, b: str(a)), \
                patch.object(host.subprocess, "check_output", return_value=b"tree") as tree:
            key = host.inputs("service")
            self.assertIn(".cargo", tree.call_args.args[0])
            self.assertIn("rust-toolchain.toml", tree.call_args.args[0])
            os.environ["SERVICE_KEY"] = "b" * 64
            self.assertNotEqual(key, host.inputs("service"))
            os.environ["SERVICE_KEY"] = ""
            with self.assertRaises(ValueError):
                host.inputs("service")
            key = host.inputs("host")
            tree.return_value = b"changed"
            self.assertNotEqual(key, host.inputs("host"))
            tree.return_value = b"tree"
            os.environ["ImageVersion"] = "v2"
            self.assertNotEqual(key, host.inputs("host"))

    def test_wrong_digest_or_unexpected_names_never_install(self):
        with tempfile.TemporaryDirectory() as tmp:
            path, folder = Path(tmp) / "artifact.zip", Path(tmp) / "release"
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
                archive.writestr("kscript", b"cli")
            item = dict(size_in_bytes=path.stat().st_size, digest="bad")
            with self.assertRaises(ValueError):
                host.unpack(path, item, folder, ["kscript"])
            item["digest"] = "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()
            with self.assertRaises(ValueError):
                host.unpack(path, item, folder, ["kscript", "kscript-css"])
            self.assertFalse(folder.exists())
            host.unpack(path, item, folder, ["kscript"])
            self.assertEqual((folder / "kscript").read_bytes(), b"cli")
