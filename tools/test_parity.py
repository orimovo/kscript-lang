import json
from pathlib import Path
import subprocess
import tempfile
import unittest

import parity


class ParityTests(unittest.TestCase):
    def test_a_script_cannot_disappear_or_lose_its_original(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            original = root / "original"
            original.mkdir()
            row = {"source": "samples/scripts/tour.kscript", "stdout": "items\n"}
            register = root / "cases.json"
            register.write_text(json.dumps({"tour": row}))
            (root / "tour.kscript").write_text("echo 'items'")
            with self.assertRaises(ValueError):
                parity.cases(root)
            source = original / "tour.kscript"
            source.write_text("// Adapted from samples/scripts/tour.kscript\necho 'items'")
            self.assertEqual(parity.cases(root)["tour"], row)
            row["kscript"] = "items 2.0\n"
            register.write_text(json.dumps({"tour": row}))
            self.assertEqual(parity.cases(root)["tour"], row)
            for extra in ({"kscript": ""}, {"other": "items\n"}):
                register.write_text(json.dumps({"tour": {**row, **extra}}))
                with self.assertRaises(ValueError):
                    parity.cases(root)
            row["source"] = "samples/scripts/../../tool"
            register.write_text(json.dumps({"tour": row}))
            with self.assertRaises(ValueError):
                parity.cases(root)

    def test_exact_output_includes_whitespace_exit_and_stderr(self):
        for status, stdout, stderr in [(0, "hello", ""), (0, "hello\n", "error"), (1, "hello\n", "")]:
            with self.assertRaisesRegex(ValueError, "diverged"):
                parity.output(subprocess.CompletedProcess([], status, stdout, stderr), "hello\n", "case")

    def test_failure_must_be_the_expected_diagnostic_without_partial_success(self):
        result = subprocess.CompletedProcess([], 3, '{"diagnostics":[{"code":"KS_ASSERT"}]}', "")
        self.assertTrue(parity.diagnostic(result, "KS_ASSERT"))
        self.assertFalse(parity.diagnostic(result, "KS_TYPE"))
        result.stdout = '{"result":{},"diagnostics":[{"code":"KS_ASSERT"}]}'
        self.assertFalse(parity.diagnostic(result, "KS_ASSERT"))

    def test_reviewed_pair_count_and_reference_groups(self):
        cases = parity.cases()
        self.assertEqual(len(cases), 16)
        suite_paths = {f"samples/scripts/tests/language/{s}.test.kscript" for s in parity.SUITES}
        paths = {row["source"] for row in cases.values()}
        self.assertEqual(len(paths & suite_paths), 10)
        self.assertEqual(len(paths - suite_paths), 5)
