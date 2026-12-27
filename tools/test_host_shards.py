"""Regression checks for exact host selection and result accounting."""
import io
import subprocess
import unittest

from host_shards import SITE_TESTS, batches, durations, partition, verify


class HostShards(unittest.TestCase):
    def test_namesakes_stay_together_and_new_cases_run_once(self):
        cases = [("lib", "same"), ("bin", "same"), ("it", "new"), ("it", "light")]
        times = {"same": 2000, "light": 50, "removed": 4000}
        self.assertCountEqual(partition(cases, times, 1, 2), cases[:2])
        self.assertCountEqual(partition(list(reversed(cases)), times, 2, 2), cases[2:])
        self.assertGreater(len(durations()), 0)

    def test_site_readers_share_a_worker_but_either_can_run_alone(self):
        cases = [("it", name) for name in SITE_TESTS]
        other = ("it", "other")
        times = dict.fromkeys(SITE_TESTS, 2000)
        self.assertEqual(partition(cases + [other], times, 1, 2), cases)
        self.assertEqual(partition(cases + [other], times, 2, 2), [other])
        for case in cases:
            self.assertEqual(partition([case, other], times, 1, 2), [case])

    def test_windows_batches_fit_and_preserve_every_name(self):
        self.assertNotEqual(durations("win32"), durations("linux"))
        names = [f"{i}::{'𐐀' * 90}" for i in range(350)]
        parts = list(batches(names, "win32"))
        self.assertGreater(len(parts), 1)
        self.assertEqual([name for part in parts for name in part], names)
        for part in parts:
            self.assertLessEqual(len(subprocess.list2cmdline(part).encode("utf-16-le")), 60000)
        self.assertEqual(list(batches(names, "linux")), [names])

    def test_equal_times_and_unknown_cases_are_deterministic(self):
        cases = [("it", f"case-{i}") for i in range(41)]
        assigned = []
        for shard in range(1, 9):
            order = cases if shard % 2 else list(reversed(cases))
            assigned.extend(partition(order, {}, shard, 8))
        self.assertCountEqual(assigned, cases)
        with self.assertRaises(ValueError):
            partition(cases[:1], {}, 2, 8)

    def test_wrong_binary_duplicate_missing_or_skipped_result_fails(self):
        case = '<testcase classname="it" name="example"/>'
        expected = [("it", "example")]
        verify(expected, io.StringIO(case))
        for body in ("", case + case, case.replace('"it"', '"bin"'),
                     case.replace("/>", "><skipped/></testcase>")):
            with self.subTest(body=body), self.assertRaises(ValueError):
                verify(expected, io.StringIO(f"<testsuite>{body}</testsuite>"))
