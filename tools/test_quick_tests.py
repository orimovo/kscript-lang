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

    def test_the_queue_builds_the_site_once_under_the_gate(self):
        workflows = ROOT / ".github/workflows"
        docs = (workflows / "docs.yml").read_text()
        site = docs.split("\njobs:\n  site:\n")[1].split("\n  released:\n")[0]
        self.assertIn("if: ${{ !startsWith(github.head_ref, 'mergify/') }}", site)
        # What makes the skip safe: ci.yml builds it on the queue commit and
        # ci-ok refuses a site job that did not run there.
        ci = (workflows / "ci.yml").read_text()
        self.assertIn("changed=true  # Test the documentation site on the queue commit too.", ci)
        self.assertIn("uses: ./.github/workflows/docs-site.yml", ci)
        self.assertRegex(ci, r"(?m)^    needs: \[platforms, .*\bsite\]$")
        self.assertIn('if $event == "push" or $chosen.catalogue == "false" then ["site"]', ci)

    def test_only_existing_module_names_enter_the_filter(self):
        names = selected(["tests/echo.rs", "src/parser/echo.rs", "tests/removed.rs",
                          "tests/x)|all().rs", "tools/check.py"], ROOT / "tests")
        self.assertEqual(names, "kind(bin) | test(/^(cli|diagnostics|echo)::/)")

    def test_changed_samples_are_run(self):
        names = selected(["examples/samples/programs/a.kscript"], ROOT / "tests")
        self.assertEqual(names, "kind(bin) | test(/^(cli|diagnostics|sample_parity)::/)")
        # The quick run leaves built programs to the full run, and only it does.
        workflows = ROOT / ".github/workflows"
        self.assertIn("KSCRIPT_SAMPLES_VM: '1'", (workflows / "quick.yml").read_text())
        for name in ("ci.yml", "tests.yml"):
            self.assertNotIn("KSCRIPT_SAMPLES_VM", (workflows / name).read_text())

    def test_queue_push_uses_the_merge_base_and_hosted_runners(self):
        workflows = ROOT / ".github/workflows"
        ci = (workflows / "ci.yml").read_text()
        self.assertIn("github.ref == 'refs/heads/main' && github.event.before", (workflows / "ci-benchmarks.yml").read_text())
        self.assertIn("fork=$(git merge-base origin/main HEAD)", ci)
        self.assertIn("libraries=true", ci)
        for path in (workflows / "ci.yml", workflows / "tests.yml", *workflows.glob("ci-package-*.yml")):
            for line in path.read_text().splitlines():
                if "vars.WARDEN_" in line:
                    self.assertIn("!startsWith(github.ref, 'refs/heads/mergify/merge-queue/')", line)
                    self.assertIn("github.event_name != 'merge_group'", line)


if __name__ == "__main__":
    unittest.main()
