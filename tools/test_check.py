import tempfile
from pathlib import Path
import unittest

from check import check_doc


class MarkdownChecks(unittest.TestCase):
    def validate(self, body):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            doc = root / "index.md"
            doc.write_text(body, encoding="utf-8")
            check_doc(doc, root)

    def test_link_and_example(self):
        self.validate("[local](index.md)\n```kscript\n[example](missing)\n```")

    def test_missing_file(self):
        with self.assertRaisesRegex(ValueError, "invalid local link"):
            self.validate("[missing](missing.md)")

    def test_unclosed_fence(self):
        with self.assertRaisesRegex(ValueError, "unclosed"):
            self.validate("```kscript")

    def test_malformed_manifest(self):
        with self.assertRaises(ValueError):
            self.validate("```json\n{bad}\n```")
