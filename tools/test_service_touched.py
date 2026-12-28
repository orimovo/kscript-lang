"""Which pull requests run the library tests with their service."""
from pathlib import Path
import unittest

from service_touched import FILES, touched

ROOT = Path(__file__).resolve().parents[1]


class ServiceTouchedTests(unittest.TestCase):
    def test_only_a_change_to_the_service_path_runs_them(self):
        self.assertTrue(touched(["README.md", "src/service.rs"]))
        self.assertFalse(touched(["README.md", "src/parser/echo.rs", "tools/check.py", "progress/note.md"]))
        self.assertFalse(touched([]))

    def test_every_listed_file_exists(self):
        # A moved file would otherwise start no run.
        self.assertEqual([path for path in sorted(FILES) if not (ROOT / path).is_file()], [])

    def test_a_pull_request_runs_them_only_when_touched(self):
        workflow = (ROOT / ".github/workflows/quick.yml").read_text(encoding="utf-8")
        self.assertIn("python3 -B tools/service_touched.py", workflow)
        self.assertEqual(workflow.count("    if: needs.touched.outputs.services == 'true'\n"), 2)
        self.assertIn("    needs: [touched, host, library-service]\n", workflow)
        self.assertIn("    uses: ./.github/workflows/compatibility.yml\n", workflow)


if __name__ == "__main__":
    unittest.main()
