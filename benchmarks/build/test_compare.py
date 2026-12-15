"""Offline checks for the native build comparison. No compilers required."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from benchmarks.build import compare

TARGET = "x86_64-unknown-linux-musl"


def matrix():
    def series(n, engines=compare.PAIR):
        return {key: [100] * n for key in engines}

    return {name: {
        "expected": expected, "edited_expected": [str(int(expected) + i) for i in (1, 2)],
        "fixture_sha256": compare.hashes(compare.fixture(name)[1]),
        "first_ns": series(2), "session_first_ns": series(1), "structural_ns": series(2),
        "baseline_build_ns": 9999, "process_ns": series(3, compare.ALL),
        "peak_kib": series(3, compare.ALL), "stripped_bytes": series(1, compare.ALL),
        "edited_process_ns": series(3), "edited_peak_kib": series(3),
        "edited_stripped_bytes": series(2),
    } for name, expected in compare.agent.ANSWERS.items()}


class BuildComparison(unittest.TestCase):
    def test_every_edit_changes_control_flow_and_answer_in_both_languages(self):
        for name, answer in compare.agent.ANSWERS.items():
            for i in range(6):
                expected, files = compare.fixture(name, i)
                self.assertEqual(expected, str(int(answer) + i))
                self.assertEqual(set(files), {"go", "kscript"})
                for source in files.values():
                    self.assertEqual(source.count("if result >= 0 { result += 1 }"), i)

    def test_missing_incorrect_and_short_series_are_invalid(self):
        for change in (
            lambda c: c.pop("types"),
            lambda c: c["startup"].update(expected="1"),
            lambda c: c["startup"].update(edited_expected=["1", "1"]),
            lambda c: c["types"]["fixture_sha256"].update(go="old"),
            lambda c: c["startup"].pop("session_first_ns"),
            lambda c: c["startup"]["process_ns"].pop("baseline"),
            lambda c: c["startup"]["first_ns"]["go"].pop(),
            lambda c: c["startup"]["structural_ns"].update(kscript=[True, 1]),
            lambda c: c["startup"]["peak_kib"].update(kscript=[1, 2, 0]),
            lambda c: c["startup"]["stripped_bytes"].update(baseline=[-1]),
            lambda c: c["startup"]["edited_process_ns"].update(go=[1, 2, 3.0]),
        ):
            data = matrix()
            change(data)
            with self.assertRaises(ValueError):
                compare.compare(data, 2, 3)

    def test_losses_include_tails_and_regressions_against_old_apps(self):
        data = matrix()
        case = data["types"]
        case["first_ns"]["kscript"] = [101, 102]
        case["structural_ns"]["kscript"] = [130, 150]
        case["process_ns"]["baseline"] = [70, 80, 90]
        case["peak_kib"]["go"] = [150, 150, 150]
        case["peak_kib"]["kscript"] = [90, 90, 200]
        rows = compare.compare(data, 2, 3)
        losses = {(r["metric"], r["stat"], r["peer"]) for r in rows if r["outcome"] == "loss"}
        self.assertEqual(losses, {
            ("first_ns", "median", "go"), ("first_ns", "p95", "go"),
            ("structural_ns", "median", "go"), ("structural_ns", "p95", "go"),
            ("process_ns", "median", "baseline"), ("process_ns", "p95", "baseline"),
            ("peak_kib", "p95", "go"), ("peak_kib", "p95", "baseline"),
        })

    def test_refuse_missing_wrong_or_numeric_reuse_flag(self):
        for result in ({"executable": "old", "reused": True}, {"executable": "app"},
                       {"executable": "app", "reused": 1}, {"executable": "app", "reused": False}):
            with self.assertRaises(ValueError):
                compare.check_reply(json.dumps({"schemaVersion": 1, "result": result}), Path("app"), True)

    def test_fresh_sources_flags_session_and_every_execution(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            cli = folder / "candidate"
            cli.write_text(f"#!{sys.executable}\n" + """
import json, sys
from pathlib import Path
assert sys.argv[3:] == ["--session", "--fast", "--target", "x86_64-unknown-linux-musl"]
for n, line in enumerate(sys.stdin):
    out = json.loads(line)["out"]
    assert not Path(out).exists()
    Path(out).write_text(str(Path(sys.argv[2]).read_text().count("result += 1")) + "\\n")
    print(json.dumps({"schemaVersion": 1, "result": {"executable": out, "reused": n > 1}}), flush=True)
""")
            cli.chmod(0o700)
            baseline = folder / "old"
            sources, launches = [], []

            def execute(command):
                if command[0] == "go":
                    self.assertEqual(command[:4], compare.GO)
                    dest, source = command[-2:]
                    sources.append(source)
                elif command[0] in (cli, baseline):
                    source, dest = command[2], command[4]
                    self.assertEqual(command[5:], (["--fast"] if command[0] == cli else [])
                                     + ["--target", TARGET])
                else:
                    launches.append(command[-1])
                    if command[0] == "/usr/bin/time":
                        command[4].write_text("128")
                    return 100, command[-1].read_bytes()
                self.assertFalse(dest.exists())
                dest.write_text(str(source.read_text().count("result += 1")) + "\n")
                return 200, json.dumps({"schemaVersion": 1, "result": {"executable": str(dest)}})

            with patch.object(compare.peers, "execute", execute):
                result = compare.workload(folder / "run", "startup", cli, baseline, 2, 3, True, TARGET, 0)
            self.assertEqual(len(set(sources)), 3)  # Two new applications and one session.
            self.assertEqual(len(launches), 4 + 6 + 1 + 3 * (3 + 2) * 2)
            self.assertEqual([path.name for path in launches[-6:]],
                             ["go-1", "kscript-1", "kscript-2", "go-2", "kscript-1", "go-1"])
            self.assertEqual(result["edited_expected"], ["1", "2"])
            self.assertEqual(result["peak_kib"]["baseline"], [128, 128, 128])
            self.assertEqual(result["edited_process_ns"]["kscript"], [100, 100, 100])

    def test_stale_edited_output_fails_in_either_measurement_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "app"
            app.write_bytes(b"binary")
            for answers in [[(1, b"0\n")], [(1, b"1\n"), (1, b"0\n")]]:
                with patch.object(compare.peers, "execute", side_effect=answers), self.assertRaises(ValueError):
                    compare.executions([("1", {"kscript": app})], 1, app.parent / "rss")


if __name__ == "__main__":
    unittest.main()
