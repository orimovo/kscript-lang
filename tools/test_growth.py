"""The growth checks: their arithmetic, their verdicts and that every built-in has a case."""

import json
from pathlib import Path
import re
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import deployed  # noqa: E402
import growth  # noqa: E402
from growth import cases, compiling  # noqa: E402


def cost(n, power, fixed=10**7):
    return fixed + round(100 * n ** power)


def counts(power):
    return [cost(n, power) for n in (1000, 2000, 4000)]


class Growth(unittest.TestCase):
    def test_workers_cover_all_growth_cases_once(self):
        for names in (cases.CASES, compiling.CASES):
            expected = growth.selected(names, "", None)
            lanes = [growth.selected(names, "", i) for i in (0, 1)]
            self.assertTrue(all(lanes))
            self.assertCountEqual(expected, lanes[0] + lanes[1])
            self.assertFalse(set(lanes[0]).intersection(lanes[1]))

    def test_order_leaves_startup_out(self):
        self.assertAlmostEqual(growth.order(counts(1), 0), 1, places=3)
        self.assertAlmostEqual(growth.order(counts(2), 0), 2, places=3)
        self.assertEqual(growth.order([5, 5, 5], 0), 0)

    def test_a_small_wobble_is_not_growth(self):
        self.assertLess(growth.order([1000, 1001, 1100], 20_000), growth.LIMIT)
        self.assertGreater(growth.order([1000, 1000, 100_000], 20_000), growth.LIMIT)

    def test_a_quadratic_case_fails_and_a_fixed_one_must_leave_the_list(self):
        for order, known, expected in [
            (1.1, False, "pass"), (2.0, False, "FAIL"), (2.0, True, "known"),
            (1.0, True, "FIXED"), (1.3, True, "known"),
        ]:
            self.assertEqual(growth.verdict(order, known, exact=True), expected)

    def test_a_failure_known_on_one_backend_still_fails_on_another(self):
        rows = [(b, "x", [1], [1], 2.0) for b in ("fast", "native")]
        _, failed = growth.report(rows, [], {}, {"x": {"order": {"fast": 2.0}}}, 0)
        self.assertEqual([row[0] for row in failed], ["native"])

    def test_counts_are_read_from_both_tools(self):
        self.assertEqual(growth.instructions("==1== I   refs:      1,234,567\n"), 1234567)
        self.assertEqual(growth.instructions("  98765  instructions retired\n"), 98765)
        with self.assertRaises(ValueError):
            growth.instructions("killed")

    def test_the_known_list_is_well_formed(self):
        growth.load()

    def test_every_built_in_of_unbounded_size_has_a_case(self):
        methods = set()
        for file in ("values", "domain", "codec"):
            text = (growth.ROOT / f"src/{file}.rs").read_text(encoding="utf-8")
            table = text.split("METHODS: &[(&str, &str, usize, &str)] = &[", 1)[1].split("\n];", 1)[0]
            found = re.findall(r'\("([^"]+)", "([^"]+)", ([0-9]+), "[^"]+"\)', table)
            self.assertEqual(len(found), table.count('("'), file)
            methods |= {f"{kind}.{name}/{count}" for kind, name, count in found
                        if kind not in cases.BOUNDED}
        self.assertGreater(len(methods), 100)
        self.assertEqual(sorted(methods - set(cases.CASES) - set(cases.ALIASES) - cases.FIXED), [])
        self.assertLessEqual(set(cases.ALIASES.values()), set(cases.CASES))
        self.assertLessEqual(set(cases.SIZES), set(cases.CASES))
        self.assertLessEqual(set(compiling.SIZES), set(compiling.CASES))


class Deployed(unittest.TestCase):
    result = {"startupInstructions": 100, "ownKiB": 100, "keptKiB": 0, "bytes": 100,
              "requestInstructions": {"page": 100}}

    def failures(self, **changes):
        baseline = {"app": deployed.gated(self.result)}
        return deployed.compare({"app": {**self.result, **changes}}, baseline)[1]

    def test_only_figures_over_the_limit_fail(self):
        self.assertEqual(self.failures(), [])
        self.assertEqual(self.failures(startupInstructions=110), [])
        for change in ({"startupInstructions": 111}, {"ownKiB": 120}, {"bytes": 111}, {"keptKiB": 5000},
                       {"requestInstructions": {"page": 111}}, {"bodyOrder": 2.0}):
            self.assertEqual(len(self.failures(**change)), 1, change)

    def test_a_figure_close_to_its_limit_is_warned_of_and_does_not_fail(self):
        baseline = {"app": deployed.gated(self.result)}
        for size, warned in ((104, False), (105, True), (110, True), (111, False)):
            rows, failed = deployed.compare({"app": {**self.result, "bytes": size}}, baseline)
            self.assertEqual(len(deployed.warnings(rows)), int(warned), size)
            self.assertEqual(bool(failed), size > 110, size)
        rows, _ = deployed.compare({"app": {**self.result, "bytes": 106}}, baseline)
        self.assertEqual(deployed.warnings(rows),
                         ["Warning: app bytes is +6.0% from its baseline; over +10% fails."])

    def test_a_fast_program_has_a_maximum_that_no_baseline_lifts(self):
        def failed(size, system="Linux", key="app fast"):
            result = {**self.result, "bytes": size}
            with mock.patch.object(deployed.platform, "system", lambda: system), \
                    mock.patch.object(deployed.platform, "machine", lambda: "x86_64"):
                # A baseline of the same size, so only the maximum can fail it.
                return deployed.compare({key: result}, {key: deployed.gated(result)})[1]

        most = deployed.MAX_FAST_BYTES
        self.assertEqual(failed(most), [])
        self.assertEqual(len(failed(most + 1)), 1)
        self.assertEqual(failed(most + 1, system="Darwin"), [])
        self.assertEqual(failed(most + 1, key="app native"), [])
        baseline = json.loads(deployed.BASELINE.read_text(encoding="utf-8"))
        for key, figures in baseline.items():
            if key.endswith(" fast"):
                self.assertLessEqual(figures["bytes"], most, key)

    def test_the_body_counts_turn_rep_movsb_off_and_no_other_count_does(self):
        started = []

        def popen(command, **options):
            started.append(options["env"].get("GLIBC_TUNABLES"))
            raise OSError("not started")

        with mock.patch.object(deployed.subprocess, "Popen", popen), \
                mock.patch.dict(deployed.os.environ, clear=False) as env:
            env.pop("GLIBC_TUNABLES", None)
            for given in (None, deployed.BODY_ENV):
                with self.assertRaises(OSError):
                    deployed.counted(["app"], None, [], [], given)
        self.assertEqual(started, [None, deployed.BODY_ENV["GLIBC_TUNABLES"]])

    def test_one_stray_count_of_a_body_does_not_decide_its_figure(self):
        # One run of the middle size counts far fewer instructions than the other two.
        counts = iter([1000, 1000, 1000, 1500, 2000, 2000, 4000, 4000, 4000])
        sizes = []

        def counted(command, folder, flags, requests, env):
            self.assertEqual(env, deployed.BODY_ENV)
            sizes.append(len(requests[0][2]))
            return next(counts)

        with mock.patch.object(deployed, "counted", counted):
            self.assertEqual(deployed.body_instructions(["app"], None, []), [1000, 2000, 4000])
        self.assertEqual(sizes, [size for size in deployed.BODIES for _ in range(3)])

    def test_pages_of_files_are_no_memory_of_the_program(self):
        status = "Name:\tapp\nVmHWM:\t    4180 kB\nVmRSS:\t    4000 kB\nRssAnon:\t 380 kB\nRssFile:\t    3616 kB\n"
        self.assertEqual(deployed.memory(status), (4000, 4180, 564))

    def test_a_figure_without_a_baseline_is_refused(self):
        with self.assertRaises(ValueError):
            self.failures(requestInstructions={"page": 100, "other": 1})


if __name__ == "__main__":
    unittest.main()
