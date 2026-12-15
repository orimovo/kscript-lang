"""Deterministic checks for the peer report, without a compiler or network."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import agent
import footprint


def fixtures(samples=30):
    cases = {}
    for name, expected in agent.ANSWERS.items():
        series = {e: agent.peers.summary([100] * samples) for e in agent.peers.ENGINES}
        if name == "types":
            for engine in ("kscript_native_repeat", "kscript_vm_repeat"):
                series[engine] = agent.peers.summary([900] * samples)
        cases[name] = {"expected": expected, "process": series}
    return cases


class CompetitionTests(unittest.TestCase):
    def test_peak_memory_checks_every_launch_and_rejects_stale_output(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "peak"
            seen = []

            def measure(command, engine, expected):
                self.assertEqual(command[:5], ["/usr/bin/time", "-f", "%M", "-o", path])
                self.assertEqual(expected, "7")
                seen.append(engine)
                path.write_text(str(200 + len(seen)))

            commands = {"go": ["first"], "kscript_native": ["second"]}
            with patch.object(agent.peers, "measure", measure):
                results = footprint.sample(commands, "7", 2, path)
            self.assertEqual(seen, ["go", "kscript_native", "kscript_native", "go"])
            self.assertEqual(results["go"], {"samples": [201, 204], "median": 202.5, "max": 204})
            with patch.object(agent.peers, "measure"), self.assertRaises(FileNotFoundError):
                footprint.sample(commands, "7", 1, path)

    def test_peak_memory_requires_positive_report(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "peak"
            with patch.object(agent.peers, "measure", lambda *_: path.write_text("0")), self.assertRaises(ValueError):
                footprint.sample({"go": ["unused"]}, "7", 1, path)

    def test_wins_and_ties_exclude_repeated_conversions(self):
        cases = fixtures()
        cases["types"]["process"]["go"] = agent.peers.summary([110] * 30)
        comparisons, requests = agent.compare(cases, 30)
        self.assertEqual(len(comparisons), 28)
        self.assertEqual(len({r["id"] for r in comparisons}), 28)
        self.assertEqual([r["id"] for r in comparisons if r["outcome"] == "win"],
                         ["types-kscript_vm-go", "types-kscript_native-go"])
        self.assertEqual(sum(r["outcome"] == "tie" for r in comparisons), 26)
        self.assertFalse(requests)

    def test_every_loss_has_a_specific_action_and_closing_criteria(self):
        cases = fixtures()
        for case in cases.values():
            case["process"]["kscript_vm"] = agent.peers.summary([200] * 30)
            case["process"]["kscript_native"] = agent.peers.summary([101] * 30)
        rows, requests = agent.compare(cases, 30)
        self.assertEqual(len(requests), 28)
        for row, request in zip(rows, requests):
            self.assertEqual(row["id"], request["id"])
            self.assertEqual(request["status"], "open")
            self.assertEqual(request["outcome"], "loss")
            self.assertIn(agent.ACTIONS[row["workload"]], request["action"])
            self.assertIn("30-sample", request["close_when"])
            modest = row["backend"] == "kscript_native"
            self.assertEqual(request["possible_noise"], modest)
            self.assertEqual(request["elapsed_change_pct"], 1 if modest else 100)
            self.assertEqual(request["ratio"], 1.01 if modest else 2)
        report = dict(samples=30, comparisons=rows, requests=requests, revision="123", dirty=False, php_command=["php", "-n"])
        summary = agent.markdown(report)
        self.assertEqual(summary.count("- [ ]"), len(requests))
        self.assertIn("Possible noise", summary)
        self.assertIn(agent.CLOSE, summary)
        self.assertIn("`php -n`", summary)
        self.assertNotIn("--system-php", summary)
        report["php_command"] = ["php"]
        self.assertIn("--system-php", agent.markdown(report))

    def test_inconsistent_or_short_runs_get_repeat_requests(self):
        for raw in ([50] * 14 + [200] * 16, [200] * 3):
            cases = fixtures(len(raw))
            cases["text_100000"]["process"]["kscript_vm"] = agent.peers.summary(raw)
            _, requests = agent.compare(cases, len(raw))
            self.assertEqual(len(requests), 2)
            for request in requests:
                self.assertTrue(request["possible_noise"])
                self.assertIn("Repeat", request["action"])
                self.assertEqual(request["slower_rounds"], raw.count(200))

    def test_malformed_samples_and_unverified_counts_fail(self):
        for bad in (0, -1, True, "1", None, float("inf"), float("nan"), 2.5):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                cases = fixtures()
                cases["startup"]["process"]["php"]["raw_ns"][0] = bad
                agent.compare(cases, 30)
        for change in ({"median_ms": 2}, {"verified_samples": 29}, {"raw_ns": [100]},
                       {"verified_samples": True}, {"p95_ms": 1}, {"raw_ns": None}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                cases = fixtures()
                cases["types"]["process"]["kscript_vm_repeat"].update(change)
                agent.compare(cases, 30)

    def test_missing_workload_peer_or_bad_answer_fails(self):
        for mutate in (lambda c: c.pop("types"), lambda c: c["types"]["process"].pop("php"),
                       lambda c: c["startup"].update(expected="bad")):
            with self.assertRaises(ValueError):
                cases = fixtures()
                mutate(cases)
                agent.compare(cases, 30)
        with self.assertRaises(ValueError):
            agent.compare(fixtures(), 0)

    def test_wrong_process_output_fails_before_reporting(self):
        for engine, output in (("kscript_vm", b'{"result":{"output":"1"}}'),
                               ("go", b"0\nextra"), ("php", b"1\n"), ("kscript_native", b"")):
            with (patch.object(agent.peers, "execute", return_value=(1, output)),
                  self.assertRaises(ValueError)):
                agent.peers.measure(["unused"], engine, "0")

    def test_first_engine_rotates_for_each_workload(self):
        def build(command):
            Path(command[command.index("-o" if command[0] == "go" else "--out") + 1]).touch()
            return 1, b""

        order = {answer: [] for answer, _ in agent.FIXTURES.values()}

        def measure(command, engine, expected):
            if engine == "php":
                self.assertEqual(command[:2], ["php", "-n"])
            order[expected].append(engine)
            return 10

        with (tempfile.TemporaryDirectory() as tmp, patch.object(agent.peers, "execute", build),
              patch.object(agent.peers, "measure", measure)):
            result = agent.peers.benchmark(Path(tmp), "cli", 4, agent.FIXTURES, php=("php", "-n"))
        self.assertEqual(set(result), set(agent.FIXTURES))
        for engines in order.values():
            self.assertEqual(len(engines), 20)  # preflight + 4 measured rounds
            self.assertEqual(set(engines[4::4]), set(agent.peers.ENGINES))


if __name__ == "__main__":
    unittest.main()
