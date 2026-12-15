import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from compatibility import BASELINE, GROUPS, REVISION, check_ledger, scan, verify


class CompatibilityChecks(unittest.TestCase):
    def test_checked_baseline(self):
        inventory = json.loads((BASELINE / "inventory.json").read_text(encoding="utf-8"))
        self.assertEqual(inventory["revision"], REVISION)
        self.assertEqual(inventory["groups"].keys(), GROUPS.keys())
        for group in inventory["groups"].values():
            self.assertGreater(group["files"], 0)
            self.assertRegex(group["sha256"], r"^[0-9a-f]{64}$")
        ledger = json.loads((BASELINE / "ledger.json").read_text(encoding="utf-8"))
        check_ledger(ledger)
        with self.assertRaisesRegex(ValueError, "missing ledger coverage"):
            check_ledger({})
        with self.assertRaisesRegex(ValueError, "missing reference fixture"):
            check_ledger(ledger, {name: [] for name in GROUPS})
        for change in ({"status": "unknown"}, {"migration": ""}):
            feature, row = next(iter(ledger.items()))
            with self.assertRaisesRegex(ValueError, "invalid migration decision"):
                check_ledger({feature: row | change})


class ReferenceChecks(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for name in (
            "samples/demo.kscript", "samples/demo.ks.xml", "samples/view.html",
            "KScript.Tests/Tests.cs", "KScript.Language.Tests/Tests.cs",
            "KScript.Tests/demo.kscript", "KScript.Docs/Docs.cs", "docs/methods/file.md",
        ):
            self.write(name, "fixture\n")
        self.write("libraries/math/index.kscript", "/// @public\nfn abs(x: int) => x\n")
        self.write("KScript.IO/IOPackage.cs", 'public override string Name => "KScript.IO";')
        self.write("site/providers/test/test.kscript", "type Test extends Provider { }")
        self.expected, _ = scan(self.root)

    def write(self, name, body):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body.encode())

    def test_declarations_ignore_build_outputs_and_checkout_line_endings(self):
        self.write("samples/demo.kscript", "fixture\r\n")
        self.write("KScript.Tests/obj/Debug/Generated.cs", "generated")
        self.write("KScript.Tests/bin/Release/demo.kscript", "copied")
        actual, _ = scan(self.root)
        verify(actual, self.expected)
        self.assertEqual(actual["runtime packages"], ["KScript.IO"])
        self.assertEqual(actual["library exports"], {"math": ["abs(x: int)"]})
        self.assertEqual(actual["site providers"], ["Test"])

    def test_renamed_source_even_when_file_count_and_contents_agree(self):
        (self.root / "samples/demo.kscript").rename(self.root / "samples/renamed.kscript")
        with self.assertRaisesRegex(ValueError, "inventory drift"):
            verify(scan(self.root)[0], self.expected)

    def test_changed_signature(self):
        self.write("libraries/math/index.kscript", "/// @public\nfn abs(x: string) => x\n")
        with self.assertRaisesRegex(ValueError, "abs.*string"):
            verify(scan(self.root)[0], self.expected)

    def test_extra_source(self):
        self.write("samples/new.ks.xml", "<kscript/>")
        with self.assertRaisesRegex(ValueError, "sample XML"):
            verify(scan(self.root)[0], self.expected)

    def test_missing_source_category_fails_closed(self):
        (self.root / "samples/view.html").unlink()
        with self.assertRaisesRegex(ValueError, "sample templates"):
            scan(self.root)

    def test_wrong_git_revision(self):
        (self.root / ".git").mkdir()
        with patch("subprocess.check_output", return_value="0" * 40):
            with self.assertRaisesRegex(ValueError, "expected reference"):
                scan(self.root)
