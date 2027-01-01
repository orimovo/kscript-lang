import json
from pathlib import Path
import tempfile
import unittest

import samples


class Samples(unittest.TestCase):
    def test_money_is_translated_in_what_csharp_printed_only(self):
        self.assertEqual(samples.expected("GBP -4.50 and GBP 12.00"), "-GBP4.50 and GBP12.00")
        self.assertEqual(samples.normalised("GBP 12.00 in 3 ms"), "GBP 12.00 in <time>")

    def test_a_fence_loses_the_indentation_of_its_closing_line(self):
        self.assertEqual(samples.dedent("x = ```text\n    a\n      b\n    ```\n"), "x = ```text\na\n  b\n    ```\n")

    def test_a_difference_says_what_it_is(self):
        item = {"id": "X", "kind": "on purpose", "what": "differs", "decision": "", "files": ["a::one"]}
        with self.assertRaises(ValueError):
            samples.gaps([item])
        item["decision"] = "02-021"
        self.assertEqual(samples.gaps([item])["a"][0]["case"], "one")

    def test_a_budget_is_divided_to_see_that_it_is_not_loose(self):
        self.assertEqual(samples.tightened("test.within(steps: 1000, run: fn() {"), "test.within(steps: 400, run: fn() {")

    def test_a_gap_of_a_program_cannot_accept_any_output(self):
        item = {"id": "X", "kind": "gap", "what": "w", "files": ["samples/a/main.kscript"]}
        with self.assertRaises(ValueError):
            samples.gaps([item])
        samples.gaps([dict(item, past="fence-indent")])

    def test_a_batch_adds_files_to_a_difference_it_does_not_define(self):
        with tempfile.TemporaryDirectory() as folder:
            one = {"differences": [{"id": "X", "kind": "gap", "what": "w", "files": ["a"]}]}
            Path(folder, "1.json").write_text(json.dumps(one))
            Path(folder, "2.json").write_text(json.dumps({"differences": [{"id": "X", "files": ["b"]}]}))
            self.assertEqual(samples.differences_of(Path(folder))[0]["files"], ["a", "b"])
            Path(folder, "3.json").write_text(json.dumps(one))
            with self.assertRaises(ValueError):
                samples.differences_of(Path(folder))

    def test_checks_in_text_and_comments_do_not_count(self):
        written = "assert(a) // assert(b)\nlet t = 'assert(c)'\ntest.fails(f, 'Type')\n"
        self.assertEqual(samples.checks(samples.NATIVE_CHECKS, _Text(written)), 2)


class _Text:
    def __init__(self, text):
        self.text = text

    def read_text(self, encoding):
        return self.text


if __name__ == "__main__":
    unittest.main()
