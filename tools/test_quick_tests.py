"""Routing and selection of the preliminary pull request checks."""
from pathlib import Path
import unittest

from quick_tests import selected

ROOT = Path(__file__).resolve().parents[1]


class QueueTests(unittest.TestCase):
    def test_entry_and_merge_are_separate(self):
        policy = (ROOT / ".mergify.yml").read_text()
        queue, merge = policy.split("    merge_conditions:\n")
        self.assertIn("branch_protection_injection_mode: merge", queue)
        self.assertIn("check-success=@github-actions/ci-quick", queue)
        self.assertIn("check-success=@github-actions/ci-ok", merge)
        self.assertIn("max_parallel_checks: 1", merge)
        self.assertIn("label=ready-to-land", merge)
        self.assertIn("queue_branch_prefix: mergify/merge-queue/", merge)
        workflows = ROOT / ".github/workflows"
        fast = (workflows / "quick.yml").read_text()
        self.assertIn("  ci-quick:\n    if: always()\n    needs: [checks, tests]", fast)
        self.assertIn('all(.[]; .result == "success")', fast)
        self.assertNotIn("continue-on-error", fast)
        self.assertNotIn(": write", fast)
        self.assertIn("CI: quick.yml", (workflows / "branch.yml").read_text())
        full = (workflows / "ci.yml").read_text()
        self.assertIn("branches: [main, 'mergify/merge-queue/**']", full)
        self.assertIn("pull_request:\n    paths: ['.mergify.yml']", full)
        self.assertIn("  ci-ok:\n    if: always()", full)

    def test_only_existing_module_names_enter_the_filter(self):
        names = selected(["tests/echo.rs", "src/parser/echo.rs", "tests/removed.rs",
                          "tests/x)|all().rs", "tools/check.py"], ROOT / "tests")
        self.assertEqual(names, "kind(bin) | test(/^(cli|diagnostics|echo)::/)")

    def test_queue_push_uses_the_merge_base_and_hosted_runners(self):
        workflows = ROOT / ".github/workflows"
        ci = (workflows / "ci.yml").read_text()
        self.assertIn("github.ref == 'refs/heads/main' && github.event.before", ci)
        self.assertIn("fork=$(git merge-base origin/main HEAD)", ci)
        self.assertIn("libraries=true", ci)
        for path in (workflows / "ci.yml", workflows / "tests.yml"):
            for line in path.read_text().splitlines():
                if "vars.WARDEN_" in line:
                    self.assertIn("!startsWith(github.ref, 'refs/heads/mergify/merge-queue/')", line)
                    self.assertIn("github.event_name != 'merge_group'", line)


if __name__ == "__main__":
    unittest.main()
