"""Protect the build and test boundary in the queue."""
from pathlib import Path
import unittest

WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"


class Overlap(unittest.TestCase):
    def test_site_restore_keeps_local_build_and_tests(self):
        site = (WORKFLOWS / "docs-site.yml").read_text()
        producer = (WORKFLOWS / "prebuild-linux.yml").read_text().split("  site-cli:")[1]
        for workflow in (producer, site):
            self.assertIn("preflight-key: docs-debug-ide-level-one", workflow)
            self.assertIn("preflight-path: target/debug/kscript", workflow)
            self.assertIn('RUSTC_WORKSPACE_WRAPPER="$PWD/target/site-rustc" cargo build --locked --features ide --bin kscript', workflow)
        self.assertIn("default: false", site)
        self.assertIn("steps.site-cli.outputs.preflight-hit != 'true'", site)
        self.assertIn("python3 -B tools/test_docs_site.py", site)

    def test_profiler_waits_for_both_compilers(self):
        profile = (WORKFLOWS / "ci-benchmarks.yml").read_text().split("\n  profile:\n")[1]
        before, after = profile.split('wait "$base_pid"')
        self.assertIn("base_pid=$!", before)
        self.assertIn("--target-dir target/candidate-build", before)
        self.assertIn("tools/pr_profile.py", after)

    def test_smoke_workers_run_every_case_and_report_failure(self):
        from contextlib import redirect_stderr
        from io import StringIO
        import runpy

        script = WORKFLOWS.parents[1] / "tests/installer/smoke.py"
        run = runpy.run_path(str(script))["run_isolated"]
        seen = []

        def case(number):
            def exercise():
                seen.append(number)
                self.assertNotEqual(number, 1)
            return unittest.FunctionTestCase(exercise)

        with redirect_stderr(StringIO()):
            self.assertFalse(run([case(i) for i in range(8)], 3))
            self.assertCountEqual(seen, range(8))
            self.assertTrue(run([case(9)], 3))
            self.assertFalse(run([], 3))
