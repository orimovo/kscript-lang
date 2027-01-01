"""Protect the build and test boundary in the queue."""
from pathlib import Path
import unittest

WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"


class Overlap(unittest.TestCase):
    def test_manual_ci_cannot_cancel_a_release_candidate(self):
        ci = (WORKFLOWS / "ci.yml").read_text()
        group = ci.split("concurrency:", 1)[1].split("jobs:", 1)[0]
        self.assertIn("ci-${{ github.event_name }}-${{ github.ref }}-${{ inputs.candidate || 'ordinary' }}", group)
        self.assertIn("cancel-in-progress: true", group)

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

    def test_smoke_waits_for_a_held_file_and_fails_if_it_stays(self):
        import runpy
        from unittest import mock

        smoke = runpy.run_path(str(WORKFLOWS.parents[1] / "tests/installer/smoke.py"))
        wait = smoke["wait_for_windows"]
        with mock.patch.object(smoke["time"], "sleep"):
            brief = mock.Mock(side_effect=[PermissionError, PermissionError, "removed"])
            self.assertEqual(wait(brief), "removed")
            stays = mock.Mock(side_effect=PermissionError)
            with self.assertRaises(PermissionError):
                wait(stays)
            self.assertEqual(stays.call_count, 51)

    def test_running_program_cases_keep_both_profiles_and_isolate_locks(self):
        from itertools import product
        import runpy

        smoke = runpy.run_path(str(WORKFLOWS.parents[1] / "tests/installer/smoke.py"))
        seen = []

        class Inventory(smoke["InstallSmoke"]):
            def check_running_program(self, prod, cwd, updates):
                for update in updates:
                    seen.append((self.home, prod, cwd == self.bin, update))

        names = unittest.defaultTestLoader.getTestCaseNames(Inventory)
        # Both real lock waits should start in the first batch of three.
        locked = [name for name in names if name.startswith("test_active_bin_")]
        self.assertEqual(len(locked), 2)
        self.assertTrue(set(locked) <= set(names[:3]))
        for name in [*locked, "test_upgrade_keeps_files_of_others_and_a_running_program"]:
            Inventory(name).debug()
        self.assertCountEqual([case[1:] for case in seen], product((True, False), repeat=3))
        self.assertEqual(len({home for home, *_ in seen}), 3)
