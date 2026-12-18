import tempfile
from pathlib import Path
import unittest

from check import check_catalogue_pins, check_doc, check_host_tests, check_suggestions


class HostTests(unittest.TestCase):
    def validate(self, listed):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "gated.rs").write_text('#![cfg(feature = "host")]\n', encoding="utf-8")
            (root / "plain.rs").write_text("fn a() {}\n", encoding="utf-8")
            workflow = root / "ci.yml"
            workflow.write_text(listed, encoding="utf-8")
            check_host_tests(root, workflow)

    def test_listed_host_test(self):
        self.validate("run: cargo test --features host,lsp --test gated")

    def test_unlisted_host_test(self):
        for line in ("run: cargo test --test gated", "run: cargo test --features host --test plain"):
            with self.assertRaises(ValueError):
                self.validate(line)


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


class ImplementedSuggestionChecks(unittest.TestCase):
    def body(self, evidence):
        return f"**1 of 1 implemented**\n| 1 | Name | Implemented | 2 | {evidence} |\n## 1. Name"

    def test_implemented_needs_code_and_measurement_links(self):
        check_suggestions(self.body("[code](src/a.rs) [bench](benchmarks/b.py)"))
        check_suggestions(self.body("[test](tests/t.rs) [data](evidence/x/y.json)"))
        for broken in ("no links", "[code](src/a.rs)", "[bench](benchmarks/b.py)"):
            with self.subTest(broken), self.assertRaises(ValueError):
                check_suggestions(self.body(broken))


class CatalogueChecks(unittest.TestCase):
    def test_workflows_select_the_catalogue_by_tag_and_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pin = root / "catalogue.json"
            pin.write_text('{"tag": "catalog/45.1", "sha256": "' + "a" * 64 + '"}', encoding="utf-8")
            fetch = "      - run: python3 -B tools/catalogue.py fetch --output target\n"
            for name in ("ci.yml", "release.yml", "docs.yml"):
                (root / name).write_text(fetch, encoding="utf-8")
            (root / "compatibility.yml").write_text(
                "        with:\n          repository: orimovo/kscript-libraries\n          ref: main\n",
                encoding="utf-8")
            check_catalogue_pins(root, pin)
            for name, broken in (
                    ("ci.yml", fetch + "  - uses: orimovo/kscript-libraries/.github/actions/catalog@" + "a" * 40),
                    ("docs.yml", fetch + "repository: orimovo/kscript-libraries\n  ref: " + "a" * 40),
                    ("compatibility.yml", "repository: orimovo/kscript-libraries\n  ref: " + "a" * 40),
                    ("release.yml", "no fetch")):
                original = (root / name).read_text(encoding="utf-8")
                (root / name).write_text(broken, encoding="utf-8")
                with self.subTest(name), self.assertRaises(ValueError):
                    check_catalogue_pins(root, pin)
                (root / name).write_text(original, encoding="utf-8")
            pin.write_text('{"tag": "main", "sha256": "' + "a" * 64 + '"}', encoding="utf-8")
            with self.assertRaises(ValueError):
                check_catalogue_pins(root, pin)
