"""The weekly coverage report, on made-up figures."""
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent / "coverage"))
import merge  # noqa: E402


class Coverage(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        (self.root / "src").mkdir()
        (self.root / "src/a.rs").write_text('fn a() {\n    return Err(denied());\n    ok();\n    Err("KS_GRANT")\n}\n')
        for name, hits in (("full.unit-kscript.lcov", (1, 0, 0, 0)), ("none.cli-kscript.lcov", (0, 0, 0, 5))):
            lines = "".join(f"DA:{n},{count}\n" for n, count in enumerate(hits, 1))
            (self.root / name).write_text(f"SF:/home/runner/work/kscript-lang/kscript-lang/src/a.rs\n{lines}end_of_record\n")
        self.rows = merge.merge(sorted(self.root.glob("*.lcov")))

    def test_a_line_that_one_program_ran_is_covered(self):
        self.assertEqual(self.rows, [{"file": "src/a.rs", "lines": 4, "covered": 2, "cli": 1, "unit": 1,
                                      "missed": [2, 3], "percent": 50.0}])

    def test_the_report_names_refusals_that_never_ran(self):
        self.assertEqual(merge.refusals(self.rows[0], self.root), [2])
        self.assertIn("| src/a.rs | 2 |", merge.report(self.rows, self.root).splitlines())

    def test_a_file_that_is_gone_has_none(self):
        self.assertEqual(merge.refusals({"file": "src/gone.rs", "missed": [1]}, self.root), [])


if __name__ == "__main__":
    unittest.main()
