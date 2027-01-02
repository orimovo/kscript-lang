import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import performance as perf


class BudgetTests(unittest.TestCase):
    def setUp(self):
        self.limits = json.loads(perf.BUDGETS.read_text(encoding="utf-8"))
        perf.validate(self.limits)

    def test_minimal_cli_and_image_omit_host_and_meter_dependencies(self):
        base = "kscript v1\nserde_json v1\n\nkscript-image v1\n"
        with patch.object(perf.subprocess, "check_output", return_value=base) as tree:
            perf.check_production_dependencies("x86_64-unknown-linux-musl")
            self.assertIn("x86_64-unknown-linux-musl", tree.call_args.args[0])
            for extra in ("socket2 v0.6.7", "stats_alloc v0.1.10 (*)", ""):
                tree.return_value = base + extra if extra else "kscript v1"
                with self.assertRaises(ValueError):
                    perf.check_production_dependencies(None)

    def test_parallel_builds_finish_before_measuring(self):
        from threading import Barrier

        for target in ([], ["--target", "x86_64-unknown-linux-musl"]):
            for failure in (None, "production", "stats_alloc"):
                with self.subTest(target=target, failure=failure), tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp) / "target"
                    self.assertFalse(root.exists())
                    meet = Barrier(2, timeout=5)
                    finished = []

                    def build(cmd, **kwargs):
                        metered = cmd[-1] == "stats_alloc"
                        timeout = 400 if "tools/pgo.py" in cmd else 150
                        self.assertEqual(kwargs, dict(cwd=perf.ROOT, check=True, timeout=timeout))
                        self.assertTrue(root.is_dir(), "Cargo stages meter next to its target")
                        meet.wait()
                        finished.append(cmd)
                        if failure == ("stats_alloc" if metered else "production"):
                            raise perf.subprocess.CalledProcessError(1, cmd)

                    prefix = ["cargo", "build", "--locked", "--release", *target, "--target-dir"]
                    production = ([perf.sys.executable, "-B", "tools/pgo.py", *target, "--target-dir", root]
                                  if target else [*prefix, root, "--no-default-features"])
                    expected = [production,
                                [*prefix, root / "meter", "--features", "stats_alloc"]]
                    with patch.object(perf, "ROOT", Path(tmp)), \
                            patch.object(perf.sys, "argv", ["performance.py", "--parallel-builds", *target]), \
                            patch.object(perf, "check_production_dependencies") as deps, \
                            patch.object(perf, "step_times"), \
                            patch.object(perf.subprocess, "run", side_effect=build), \
                            patch.object(perf, "check", side_effect=lambda *_a, **_kw:
                                         self.assertCountEqual(finished, expected)) as measured:
                        if failure:
                            with self.assertRaises(perf.subprocess.CalledProcessError):
                                perf.main()
                            measured.assert_not_called()
                        else:
                            perf.main()
                            measured.assert_called_once()
                        deps.assert_called_once_with(target[-1] if target else None)
                        self.assertCountEqual(finished, expected)

    def test_invalid_or_missing_budget_fails(self):
        for invalid in (float("nan"), float("inf"), True, -1, 0, "1", None):
            self.limits["vm_ms"]["imported"] = invalid
            with self.assertRaises(ValueError):
                perf.validate(self.limits)
        del self.limits["vm_ms"]["imported"]
        with self.assertRaises(ValueError):
            perf.validate(self.limits)

    def test_confirmed_timing_failures(self):
        for values, failed in [([1], False), ([2, 2], True), ([2, 1, 1], False),
                               ([2, 1, 2], True)]:
            self.assertEqual(perf.check_time("test", 1, iter(values).__next__),
                             (values, failed))
        with self.assertRaises(ValueError):
            perf.check_time("test", 1, lambda: float("nan"))

    def test_rss_requires_checked_output_and_positive_measurement(self):
        def measured(command):
            command[4].write_text(raw)
            return output

        with patch.object(perf, "execute", side_effect=measured):
            raw = "1234\n"
            output = b'{"result":{"output":"524288"}}'
            self.assertEqual(perf.peak_kib("cli", "aliases", "vm"), 1234)
            with self.assertRaisesRegex(ValueError, "output mismatch"):
                perf.peak_kib("app", "aliases", "native")
            output = b"524288\n"
            self.assertEqual(perf.peak_kib("app", "aliases", "native"), 1234)
            for raw in ("", "0", "-1", "KiB", "1\n2"):
                with self.assertRaisesRegex(ValueError, "invalid peak"):
                    perf.peak_kib("app", "aliases", "native")

    def test_bad_output_and_incomplete_work_fail(self):
        good = dict(output=perf.SQUARE, samplesNs=[1]*9, medianNs=1, modules=2, heap=None)
        perf.vm_result("imported", good, False)
        for change in (dict(output=""), dict(samplesNs=[1]*8), dict(modules=1),
                       dict(medianNs=2), dict(heap={})):
            with self.assertRaises(ValueError):
                perf.vm_result("imported", good | change, False)
        for heap in (None, {}, dict(allocations=0, bytes=1, reallocations=0)):
            with self.assertRaises(ValueError):
                perf.vm_result("imported", good | dict(heap=heap), True)
        with patch.object(perf, "execute", return_value=b"wrong\n"), self.assertRaises(ValueError):
            perf.native("app", "imported")

    def test_real_gate_rejects_each_metric(self):
        import contextlib
        import io
        from pathlib import Path
        import tempfile

        def fake_vm(cli, name, metered=False):
            return {"heap": {"allocations": 1, "reallocations": 1, "bytes": 1},
                    "samplesNs": [1000000]*9}

        with (tempfile.TemporaryDirectory() as directory,
              contextlib.redirect_stdout(io.StringIO()),
              patch.dict(perf.os.environ, {"GITHUB_STEP_SUMMARY": ""}),
              patch.object(perf, "vm", fake_vm),
              patch.object(perf, "peak_kib", return_value=1024) as rss,
              patch.object(perf, "native", return_value=[1000000]*9),
              patch.object(perf, "execute", side_effect=lambda cmd, **kw: cmd[-1].write_bytes(b"ok"))):
            perf.check(self.limits, Path(__file__), "meter", Path(directory))
            rss.side_effect = [1024, 1024, 13000] + [1024] * 9
            with self.assertRaisesRegex(ValueError, "types vm peak RSS"):
                perf.check(self.limits, Path(__file__), "meter", Path(directory))
            rss.side_effect = None
            self.limits["vm_heap"]["imported"]["calls"] = 1
            self.limits["vm_heap"]["shop"]["bytes"] = 0.5
            self.limits["vm_ms"]["inline"] = 0.5
            self.limits["native_ms"]["startup"] = 0.5
            self.limits["native_bytes"] = 1
            self.limits["cli_bytes"] = 1
            self.limits["package_ratio"] = 0.5
            with self.assertRaisesRegex(ValueError, "production CLI bytes.*allocation calls.*allocated bytes.*VM ms.*imported / local.*executable bytes.*native ms"):
                perf.check(self.limits, Path(__file__), "meter", Path(directory))
