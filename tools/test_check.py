import tempfile
from pathlib import Path
import unittest

from check import check_catalogue_pins, check_doc, check_suggestions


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


class SuggestionChecks(unittest.TestCase):
    def test_tracking_and_evidence(self):
        body = "**0 of 1 implemented**\n| 1 | Name | Proposed | 2 | Try it |\n## 1. Name"
        check_suggestions(body)
        for broken in (body.replace("0 of", "1 of"), body.replace("## 1.", "## 2."),
                       body.replace("Proposed", "Unknown"), body.replace("Proposed", "Implemented")):
            with self.assertRaises(ValueError):
                check_suggestions(broken)


class CatalogueChecks(unittest.TestCase):
    def test_paired_immutable_pins(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            prefix = "  - uses: orimovo/kscript-libraries/.github/actions/catalog@"
            pin = prefix + "a" * 40
            (root / "ci.yml").write_text(pin, encoding="utf-8")
            release = root / "release.yml"
            release.write_text(pin, encoding="utf-8")
            check_catalogue_pins(root)
            for broken in ("", prefix + "main", "# " + pin, pin + "\n" + pin, prefix + "b" * 40):
                release.write_text(broken, encoding="utf-8")
                with self.assertRaises(ValueError):
                    check_catalogue_pins(root)
