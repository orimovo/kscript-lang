import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import failed_tests

REPORT = """<?xml version="1.0"?><testsuites><testsuite name="it">
<testcase name="cli::good"/><testcase name="memory::b"><failure/></testcase>
<testcase name="memory::a"><error/></testcase></testsuite></testsuites>"""


class FailedTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "junit.xml"
        self.summary = Path(tmp.name) / "summary"

    def test_only_failed_tests_are_named(self):
        self.path.write_text(REPORT, encoding="utf-8")
        self.assertEqual(failed_tests.failures(self.path), ["memory::a", "memory::b"])

    def test_a_failure_without_a_failed_test_still_reports_an_error(self):
        self.assertIsNone(failed_tests.failures(self.path))
        self.path.write_text("cut off <", encoding="utf-8")
        self.assertIsNone(failed_tests.failures(self.path))
        for names in (None, []):
            lines, summary = failed_tests.report(names)
            self.assertTrue(lines[0].startswith("::error"))
            self.assertFalse(summary)

    def test_a_name_cannot_start_a_second_command(self):
        lines, summary = failed_tests.report(["a\n::set-output name=x::`y`"])
        self.assertEqual(sum(line.count("\n") for line in lines), 0)
        self.assertEqual([line.count("`") for line in summary if "set-output" in line], [2])

    def test_the_summary_lists_what_the_annotations_leave_out(self):
        names = [f"t{number}" for number in range(failed_tests.ANNOTATIONS + 5)]
        body = "".join(f'<testcase name="{name}"><failure/></testcase>' for name in names)
        self.path.write_text(f"<testsuites>{body}</testsuites>", encoding="utf-8")
        with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(self.summary)}), mock.patch("builtins.print") as out:
            failed_tests.main(self.path)
        self.assertEqual(out.call_args[0][0].count("::error"), failed_tests.ANNOTATIONS)
        self.assertEqual(sum(self.summary.read_text().count(f"`{name}`") for name in names), len(names))


if __name__ == "__main__":
    unittest.main()
