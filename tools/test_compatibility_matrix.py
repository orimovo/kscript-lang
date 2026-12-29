"""The CI matrix must cover exactly what the unpartitioned command runs."""
from collections import Counter
import contextlib
import importlib.util
import io
from pathlib import Path
import re
import threading
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("suite", ROOT / "tests/attacks/attacks.py")
suite = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(suite)


def inventory(*args):
    seen = Counter()

    def record(results, target, source, work, only, entries):
        seen.update((target.name, entry) for entry in entries)

    def prepare(target, source, entry, work):
        seen[target.name, entry] += 1
        return (["test"], work, [])

    def register(*args):
        seen["compiler", "authority"] += 1

    argv = ["suite", __file__, "--catalog", __file__, "--service", __file__, "--targets", "build,native,vm", *args]
    with patch.object(suite.sys, "argv", argv), patch.object(suite, "project"), \
            patch.object(suite, "authority", register), patch.object(suite, "attack", record), \
            patch.object(suite.Target, "prepare", prepare), patch.object(suite, "stored", return_value=[]), \
            contextlib.redirect_stdout(io.StringIO()):
        if suite.main():
            raise AssertionError("fixture orchestration failed")
    return seen


class CompatibilityMatrix(unittest.TestCase):
    def test_mac_package_overlaps_both_targets_and_keeps_the_failure_and_comparison(self):
        ready = threading.Barrier(2, timeout=5)
        output = io.StringIO()

        def check(results, target, source, work, only, entries):
            ready.wait()
            self.assertEqual(entries, ["main", "plain"])
            for entry in entries:
                def compare():
                    if entry == "plain" and target.name == "vm":
                        raise AssertionError("deliberate failure")
                results.run(target.name, entry, "compare", compare)

        argv = ["suite", __file__, "--catalog", __file__, "--production", __file__, "--parallel-targets"]
        with patch.object(suite.sys, "argv", argv), patch.object(suite, "project"), \
                patch.object(suite.shutil, "copytree"), patch.object(suite, "command"), \
                patch.object(suite, "authority") as authority, patch.object(suite, "attack", check), \
                contextlib.redirect_stdout(output):
            self.assertEqual(suite.main(), 1)
        authority.assert_called_once()
        self.assertEqual(output.getvalue().count("the_minimal_cli_does_not_serve"), 1)
        self.assertIn("differs    plain compare: {'build': 'pass', 'vm': 'FAIL'}", output.getvalue())
        self.assertIn("1 FAIL, 5 pass, 1 differ between targets", output.getvalue())

    def test_parallel_mode_rejects_shared_target_folders_and_service_runs(self):
        for extra in (["--targets", "vm,vm"], ["--service", __file__]):
            argv = ["suite", __file__, "--catalog", __file__, "--parallel-targets", *extra]
            with self.subTest(args=extra), patch.object(suite.sys, "argv", argv), \
                    contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as stopped:
                suite.main()
            self.assertEqual(stopped.exception.code, 2)

    def test_standalone_matrix_keeps_each_cross_target_comparison(self):
        workflow = (ROOT / ".github/workflows/compatibility.yml").read_text(encoding="utf-8")
        job = workflow.split("\n  integration:\n")[1].split("\n  platform-packages:")[0]
        self.assertIn("fail-fast: false", job)
        self.assertIn('--fixture "${{ matrix.lane }}"', workflow)
        lanes = re.search(r"lane: \[([^]]+)\]", job)[1].split(", ")
        whole = inventory()
        self.assertEqual(sum(whole.values()), 13)
        pieces = [inventory("--fixture", lane) for lane in lanes]
        self.assertEqual(sum(pieces, Counter()), whole)
        for entry in ("main", "plain", "data", "seed"):
            self.assertEqual(sum(("build", entry) in part for part in pieces), 1)
            for part in pieces:
                self.assertIn(sum(part[target, entry] for target in ("build", "native", "vm")), (0, 3))
