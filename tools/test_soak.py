import re
import unittest
from pathlib import Path

import soak

QUICK = [0.01] * 25


class SlowAfter(unittest.TestCase):
    def late(self, *times):
        return QUICK[len(times):] + list(times)

    def test_a_paused_runner_is_not_a_slow_service(self):
        self.assertFalse(soak.slow_after([]))
        self.assertFalse(soak.slow_after([QUICK] * 12))
        self.assertFalse(soak.slow_after([QUICK] * 11 + [self.late(1.2, 3)]))

    def test_a_slow_service_is(self):
        self.assertTrue(soak.slow_after([QUICK] * 11 + [self.late(1.1, 1.1, 1.1)]))
        self.assertTrue(soak.slow_after([QUICK] * 8 + [self.late(1.1)] * 4))
        self.assertTrue(soak.slow_after([QUICK] * 11 + [self.late(soak.BUSY + 1)]))


class Chosen(unittest.TestCase):
    EVERY = ["native", "fast", "static", "vm"]

    def test_everything_unless_told(self):
        self.assertEqual(soak.chosen(self.EVERY, None), soak.CHECKS)

    def test_one_check(self):
        self.assertEqual(soak.chosen(self.EVERY, ["fast:128"]), [("fast", 128, 24)])

    def test_nothing_chosen_fails(self):
        for kinds, only in ((self.EVERY, ["fast:64"]), (["vm"], ["fast:128"]), ([], None)):
            with self.assertRaises(SystemExit) as stopped:
                soak.chosen(kinds, only)
            self.assertTrue(stopped.exception.code)

    def test_one_compiler_per_run_even_on_a_partial_retry(self):
        workflow = (Path(soak.ROOT) / ".github/workflows/ci-benchmarks.yml").read_text()
        build = workflow.split("\n  soak-build:\n", 1)[1].split("\n\n", 1)[0]
        job = workflow.split("\n  soak:\n", 1)[1].split("\n\n", 1)[0]
        self.assertNotIn("matrix:", build)
        self.assertIn("cargo build --locked --release --features host,fast-build --bin kscript", build)
        self.assertIn("name: soak-compiler-${{ github.run_attempt }}", build)
        self.assertIn("needs: soak-build", job)
        self.assertIn("name: soak-compiler-${{ needs.soak-build.outputs.attempt }}", job)
        self.assertNotIn("cargo build", job)
        self.assertIn("chmod +x target/release/kscript", job)
        gate = (Path(soak.ROOT) / ".github/workflows/ci.yml").read_text().split("\n  ci-ok:\n")[1]
        self.assertIn('"soak-build", "soak"', gate)

    def test_ci_runs_every_check_once(self):
        workflow = (Path(soak.ROOT) / ".github/workflows/ci-benchmarks.yml").read_text()
        job = workflow.split("\n  soak:\n", 1)[1].split("\n\n", 1)[0]
        listed = re.search(r"^ +check: \[(.*)\]$", job, re.MULTILINE)[1].split(", ")
        self.assertEqual(sorted(one.strip("'") for one in listed),
                         sorted(soak.name(kind, memory) for kind, memory, _ in soak.CHECKS))
        self.assertIn("--only ${{ matrix.check }}", job)


if __name__ == "__main__":
    unittest.main()
