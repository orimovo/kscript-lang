"""The CI matrix must cover exactly what the unpartitioned command runs."""
from collections import Counter
import contextlib
import importlib.util
import io
from pathlib import Path
import re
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
