from collections import Counter
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import pr_profile as pr


HEADER = "cmd: kscript\nevents: Ir\nfl=source.rs\nfn=compile\n"


class ProfileTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        # Resolve: the profiler resolves binary paths, and macOS temp dirs are symlinks.
        self.out = Path(temp.name).resolve()
        self.job = self.out / "job.md"
        self.base = self.out / "base"
        self.candidate = self.out / "candidate"

    def test_exact_threshold_equal_decrease_and_noise(self):
        for before, delta, fails in [(500_000, 0, False), (500_000, -90_000, False),
                                     (500_000, 50_000, False), (500_000, 50_001, True),
                                     (10_000, 10_000, False), (10_000, 10_001, True)]:
            with self.subTest(before=before, delta=delta):
                row = pr.compare("run", "types", Counter(vm=before), Counter(vm=before + delta))
                self.assertEqual(row["failed"], fails)
                self.assertEqual(row["delta"], delta)

    def test_function_totals_and_largest_increase(self):
        raw = self.out / "raw"
        raw.write_text(HEADER + "1 10\n2 20\nfn=parse\n1 15\nfl=other.rs\nfn=compile\n0 5\nsummary: 50\n")
        self.assertEqual(pr.parse_profile(raw), Counter(compile=35, parse=15))
        base = Counter(parse=100, compile=80, emit=50)
        row = pr.compare("check", "mixed", base, base + Counter(extra=40))
        self.assertEqual(row["hotspots"][-1], {"function": "extra", "base": 0,
                                                "candidate": 40, "delta": 40})

    def test_missing_truncated_inconsistent_or_corrupt_profiles(self):
        raw = self.out / "raw"
        with self.assertRaises(ValueError):
            pr.parse_profile(raw)
        for data in ("", HEADER, HEADER + "1 9\n", HEADER + "1 9\nsummary: 8\n",
                     HEADER + "1 0\nsummary: 0\n", HEADER + "1 -1\n2 2\nsummary: 1\n",
                     HEADER + "1 5\nsummary: 5\nsummary: 5\n", HEADER + "1 2 3\nsummary: 2\n",
                     HEADER.replace("Ir", "Dr") + "1 9\nsummary: 9\n",
                     HEADER.replace("fn=compile\n", "") + "1 9\nsummary: 9\n"):
            with self.subTest(data=data), self.assertRaises(ValueError):
                raw.write_text(data)
                pr.parse_profile(raw)

    def run_profile(self, run):
        with (patch.object(pr.subprocess, "run", side_effect=run),
              patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(self.job)}),
              contextlib.redirect_stdout(io.StringIO())):
            return pr.profile(self.base, self.candidate, self.out)

    def test_gate_uses_matching_fixtures_and_publishes_regression_safely(self):
        calls = []
        symbol = "unsafe`|<img src=x> [link](url)\x1b"

        def run(command, **options):
            binary, mode, path, flag = command[-4:]
            self.assertEqual(flag, "--json")
            self.assertEqual(options["cwd"], pr.ROOT)
            self.assertEqual(options["timeout"], 60)
            self.assertTrue(options["check"])
            self.assertNotIn("GITHUB_STEP_SUMMARY", options["env"])
            calls.append((binary, mode, path))
            case = "mixed" if path == pr.fixture("mixed") else "types"
            result = {"diagnostics": []} if mode == "check" else {"output": pr.EXPECTED[case][:-1]}
            options["stdout"].write(json.dumps({"schemaVersion": 1, "result": result}).encode())
            raw = Path(command[-5].split("=", 1)[1])
            count = typed_cost if (binary, mode, case) == (self.candidate, "run", "types") else 100_000
            raw.write_text(HEADER + f"fn={symbol}\n1 {count}\nsummary: {count}\n")

        typed_cost = 125_000
        self.assertTrue(self.run_profile(run))
        self.assertEqual(calls, [(binary, mode, path) for mode in ("check", "run")
                                 for path in ("examples/bench/mixed.kscript", "benchmarks/types/main.kscript")
                                 for binary in (self.base, self.candidate)])
        self.assertEqual(len(list(self.out.glob("*.cachegrind"))), 8)
        report = json.loads((self.out / "profile.json").read_text())
        self.assertEqual([r["failed"] for r in report["workloads"]], [False, False, False, True])
        self.assertEqual(report["workloads"][-1]["hotspots"][0]["function"], symbol)
        summary = self.job.read_text()
        self.assertEqual(summary, (self.out / "profile.md").read_text())
        self.assertIn("run types | 100,000 | 125,000 | +25,000 | +25.00% | FAIL", summary)
        self.assertIn("cg_annotate --diff base-run-types.cachegrind candidate-run-types.cachegrind", summary)
        for unsafe in ("unsafe`|", "<img", "[link]", "\x1b"):
            self.assertNotIn(unsafe, summary)
        typed_cost = 100_003
        self.assertFalse(self.run_profile(run))
        self.assertNotIn("FAIL", (self.out / "profile.md").read_text())

    def test_missing_or_incorrect_json_and_stale_output_block_success(self):
        raw = self.out / "out.cachegrind"
        for mode, data, error in [
            ("run", b"", "JSON"),
            ("run", b'{"schemaVersion":1,"result":{"output":"0"}}', "JSON"),
            ("check", b'{"schemaVersion":1,"result":{"diagnostics":["bad"]}}', "JSON"),
            ("check", b'{"schemaVersion":true,"result":{"diagnostics":[]}}', "JSON"),
            ("check", b'{"schemaVersion":1,"result":{"diagnostics":[1],"diagnostics":[]}}', "JSON"),
            ("check", b'{"schemaVersion":1,"result":{"diagnostics":[]}}', "Cachegrind"),
        ]:
            raw.write_text(HEADER + "1 9\nsummary: 9\n")
            with (self.subTest(data=data), self.assertRaisesRegex(ValueError, error),
                  patch.object(pr.subprocess, "run", side_effect=lambda *args, **opts: opts["stdout"].write(data))):
                pr.measure(self.base, mode, "types", raw)

    def test_only_the_base_run_accepts_the_previous_output(self):
        raw = self.out / "out.cachegrind"
        data = json.dumps({"schemaVersion": 1, "result": {"output": pr.PREVIOUS["mixed"][:-1]}}).encode()

        def run(*args, **opts):
            opts["stdout"].write(data)
            raw.write_text(HEADER + "1 9\nsummary: 9\n")

        with patch.object(pr.subprocess, "run", side_effect=run):
            self.assertEqual(sum(pr.measure(self.base, "run", "mixed", raw, base=True).values()), 9)
            with self.assertRaisesRegex(ValueError, "JSON"):
                pr.measure(self.candidate, "run", "mixed", raw)

    def test_timeout_and_missing_executable_are_reported_without_child_output(self):
        for failure in [subprocess.TimeoutExpired(["unsafe"], 60), FileNotFoundError("unsafe"),
                        subprocess.CalledProcessError(1, ["unsafe"], stderr=b"::warning::unsafe")]:
            self.assertTrue(self.run_profile(failure))
            self.assertIn("FAIL", self.job.read_text())
            self.assertIn(type(failure).__name__, self.job.read_text())
            self.assertNotIn("unsafe", self.job.read_text())


if __name__ == "__main__":
    unittest.main()
