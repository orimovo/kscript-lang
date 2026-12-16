from contextlib import redirect_stdout
import io
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import conciseness
import parity


class MeasurementTests(unittest.TestCase):
    def test_exact_ten_percent_and_single_character_over(self):
        self.assertFalse(conciseness.over_limit(10, 11))
        self.assertTrue(conciseness.over_limit(10, 12))
        self.assertFalse(conciseness.over_limit(11, 12))
        self.assertTrue(conciseness.over_limit(11, 13))
        self.assertTrue(conciseness.over_limit(10**18, 11 * 10**17 + 1))
        for a, b in ((0, 1), (1, 0)):
            with self.assertRaises(ValueError):
                conciseness.over_limit(a, b)

    def test_layout_comments_bom_and_crlf(self):
        source = "\ufeff/// doc\r\n\r\n\tlet x = 1 // comment\r\n/*two\r\n lines */echo x\r\n"
        self.assertEqual(conciseness.measure(source), (len("letx=1echox"), 2))
        self.assertEqual(conciseness.measure("a  + b")[0], conciseness.measure("a+b")[0])
        self.assertEqual(conciseness.measure("a /* n */ + b"), (3, 1))

    def test_keep_escapes_unicode_and_comment_markers_inside_strings(self):
        for text in [r"'https://example.com'", r'"a \" // b"', r"'a \' /*b*/ c'", "'é 雪'"]:
            self.assertEqual(conciseness.measure(f"echo {text} // note"), (4 + len(text), 1))
        nested = 'echo "URL { url->before("//") }"'
        self.assertEqual(conciseness.measure(nested), (len('echo"URL {url->before("//")}"'), 1))

    def test_keep_raw_block_data_and_reject_missing_delimiters(self):
        block = "```html\n<p>// a /* b */</p>\n```"
        self.assertEqual(conciseness.measure("echo " + block), (4 + len(block), 3))
        for bad in ["/* missing", "echo 'oops", 'echo "x {', "```html\n"]:
            with self.assertRaises(ValueError):
                conciseness.measure(bad)

    def test_import_and_local_helpers_count_once(self):
        with TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            main = root / "main.kscript"
            helper = root / "helper.kscript"
            main.write_text('import "./helper.kscript" as helper\necho helper.value()\n')
            helper.write_text("export fn value() => 2\n")
            result = conciseness.program(root, [main, helper, helper])
            expected = 'import"./helper.kscript"ashelperechohelper.value()exportfnvalue()=>2'
            self.assertEqual((result.chars, result.lines), (len(expected), 3))
            with self.assertRaisesRegex(ValueError, "uncounted import"):
                conciseness.program(root, [main])
            with self.assertRaisesRegex(ValueError, "empty program"):
                conciseness.program(root, [])


class AuditTests(unittest.TestCase):
    def test_every_parity_pair_and_framework_case_is_registered(self):
        data = conciseness.inventory(conciseness.ROOT, None)
        cases = {p.name: p for p in data.pairs}
        self.assertEqual(set(cases), parity.cases().keys() | {"email", "integer-math", "health", "ping", "markdown"})
        self.assertEqual(len(cases["health"].original.files), 3)
        self.assertIn("examples/issues/main.kscript", data.remaining)
        self.assertGreater(data.total, data.covered)
        self.assertIsNone(data.missing)
        self.assertIn("examples/mathlib/packages/integer-math/src/index.kscript", data.math.files)

    def test_unpaired_library_examples_are_visible_but_cannot_change_the_score(self):
        with TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            extra = root / "examples/unmatched/main.kscript"
            extra.parent.mkdir(parents=True)
            extra.write_text("echo 'hello'\n")
            data = conciseness.inventory(conciseness.ROOT, None, root)
            self.assertEqual(data.library_examples, {"examples/unmatched/main.kscript": (11, 1)})
            self.assertNotIn("unmatched", {pair.name for pair in data.pairs})
            self.assertIn("examples/unmatched/main.kscript", "\n".join(conciseness.report(*data)))

    def test_report_names_a_real_regression_and_still_writes_on_failure(self):
        with TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            shutil.copytree(conciseness.ROOT / "examples", root / "examples")
            shutil.copytree(conciseness.ROOT / "tests/reference", root / "tests/reference")
            report = root / "out/audit.md"
            extra = root / "examples/compatibility/framework/ping/native/helpers.kscript"
            extra.write_text("fn helper() => 'additional application code'\n")
            with patch.object(conciseness, "ROOT", root), redirect_stdout(io.StringIO()) as output:
                args = ["--report", str(report)]
                self.assertEqual(conciseness.main(["--check", *args]), 1)
                self.assertIn("OVER ping", output.getvalue())
                self.assertIn("ping** exceeds", report.read_text())
                self.assertIn("additional application code", report.read_text())
                self.assertEqual(conciseness.main(args), 0)
                (root / "examples/compatibility/framework/extra.kscript").write_text("echo 1")
                with self.assertRaisesRegex(ValueError, "Unregistered comparison"):
                    conciseness.main(args)

    def test_incomplete_reference_is_an_error_even_in_report_mode(self):
        with TemporaryDirectory() as directory:
            report = Path(directory) / "invalid.md"
            run = subprocess.run([sys.executable, "-B", conciseness.__file__, "--reference-tree", directory,
                                  "--report", report], capture_output=True, text=True, timeout=10)
            self.assertEqual(run.returncode, 2)
            self.assertIn("Audit incomplete", run.stderr)
            self.assertFalse(report.exists())
