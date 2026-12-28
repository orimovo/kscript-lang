import tempfile
import unittest
from pathlib import Path

import parity_counts

TABLE = "| [Language](language.md) | {} |\n| **Total** | {} |\n"
STALE = TABLE.format("0 | 0 | 0 | 0 | 0 | 0", "**0** | **0** | **0** | **0** | **0** | **0**")
FRESH = TABLE.format("3 | 1 | 1 | 1 | 0 | 1", "**3** | **1** | **1** | **1** | **0** | **1**")
ROWS = (
    "[All areas](README.md). {} work.\n\n"
    "| 01-001 | a \\| b | ✅ Works |  |\n"
    "| 01-002 | c | 🔨 Partly | high |\n"
    "| 01-003 | d | ❌ Missing | low |\n"
)


class Recount(unittest.TestCase):
    def files(self, readme, area):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        (root / "README.md").write_text(readme, encoding="utf-8")
        (root / "language.md").write_text(area, encoding="utf-8")
        return root

    def test_counts_rows_into_the_table_and_the_header(self):
        root = self.files(STALE, ROWS.format("0 of 0"))
        new = parity_counts.recount(root)
        self.assertEqual(new[root / "README.md"], FRESH)
        self.assertEqual(new[root / "language.md"], ROWS.format("1 of 3"))

    def test_current_totals_change_nothing(self):
        self.assertEqual(parity_counts.recount(self.files(FRESH, ROWS.format("1 of 3"))), {})

    def test_a_conflict_in_the_totals_is_recounted(self):
        for base in ("", f"||||||| base\n{STALE}"):
            both = f"<<<<<<< HEAD\n{STALE}{base}=======\n{FRESH}>>>>>>> main\n"
            root = self.files(both, ROWS.format("1 of 3"))
            self.assertEqual(parity_counts.recount(root), {root / "README.md": FRESH})

    def test_any_other_conflict_stops_the_count(self):
        row = "<<<<<<< HEAD\n| 01-004 | e | ✅ Works |\n=======\n| 01-005 | f | ✅ Works |\n>>>>>>> main\n"
        with self.assertRaisesRegex(ValueError, "language.md"):
            parity_counts.recount(self.files(STALE, ROWS.format("0 of 0") + row))
        mixed = f"<<<<<<< HEAD\nOne note.\n{STALE}=======\nAnother note.\n{FRESH}>>>>>>> main\n"
        with self.assertRaisesRegex(ValueError, "README.md"):
            parity_counts.recount(self.files(mixed, ROWS.format("1 of 3")))

    def test_a_row_without_a_state_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "01-009"):
            parity_counts.recount(self.files(STALE, "| 01-009 | g | soon |\n"))


if __name__ == "__main__":
    unittest.main()
