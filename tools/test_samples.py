from pathlib import Path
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
            samples.gaps({"differences": [item]})
        item["decision"] = "02-021"
        self.assertEqual(samples.gaps({"differences": [item]})["a"][0]["case"], "one")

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
