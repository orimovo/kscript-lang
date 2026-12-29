"""Regression checks for exact host selection and result accounting."""
import io
import subprocess
import unittest

from host_shards import SITE_TESTS, batches, default_durations, durations, inventory, partition, priorities, verify


class HostShards(unittest.TestCase):
    def test_priorities_change_order_only_and_ignore_stale_or_unsafe_names(self):
        config = priorities(["slow::test", "medium", "new", "odd')"], {
            "slow::test": 12000, "medium": 2000, "removed": 60000, "odd')": 8000,
        })
        self.assertIn("test(=slow::test)'\npriority = 12", config)
        self.assertIn("test(=medium)'\npriority = 2", config)
        self.assertEqual(config.count("priority ="), 2)
        self.assertNotIn("threads-required", config)

    def test_linux_and_windows_push_estimates_change_placement_only(self):
        name = "struct_unions::a_value_checked_as_another_struct_is_no_longer_the_member"
        for platform, count in (("linux", 11), ("win32", 16)):
            ordinary = default_durations(platform)
            push = default_durations(platform, unbatched=True)
            self.assertGreater(push[name], ordinary[name])
            cases = [("it", key) for key in push] + [("it", "new"), ("lib", "new")]
            for times in (ordinary, push):
                shards = [partition(cases, times, i, count, default=True, platform=platform)
                          for i in range(1, count + 1)]
                self.assertCountEqual([case for shard in shards for case in shard], cases)

    def test_push_costs_include_recent_slow_tests_on_both_native_platforms(self):
        case = "model_filters::a_variable_keeps_one_model"
        for platform in ("darwin", "win32"):
            batched = default_durations(platform)
            push = default_durations(platform, unbatched=True)
            self.assertGreater(push[case], batched.get(case, 100) + 7000)
            cases = [("it", name) for name in push] + [("it", "new"), ("lib", "new")]
            partitions = [partition(cases, push, i, 16, default=True, platform=platform)
                          for i in range(1, 17)]
            self.assertCountEqual([case for part in partitions for case in part], cases)

    def test_windows_host_reserves_time_for_the_offline_partitions(self):
        # One second of wall time per four seconds of test cases.
        cases = [("it", f"case-{i}") for i in range(800)]
        times = {name: 4000 for _, name in cases}
        for offline in ([1, 4, 1, 6, 1, 14, 3, 21], [1, 14, 3, 5, 1, 1, 1, 21, 1, 2]):
            count = len(offline)
            parts = [partition(cases if i % 2 else list(reversed(cases)), times, i, count, platform="win32")
                     for i in range(1, count + 1)]
            self.assertCountEqual([case for part in parts for case in part], cases)
            totals = [len(part) + cost for part, cost in zip(parts, offline)]
            self.assertLessEqual(max(totals) - min(totals), 1)
        for count, platform in ((8, "linux"), (4, "win32")):
            for i in range(1, count + 1):
                self.assertEqual(len(partition(cases, times, i, count, platform=platform)), 800 // count)

    def test_windows_offline_reservations_do_not_empty_small_host_shards(self):
        cases = [("it", f"case-{i}") for i in range(8)]
        times = {"case-0": 50000}
        parts = [partition(cases, times, i, 8, platform="win32") for i in range(1, 9)]
        self.assertCountEqual([case for part in parts for case in part], cases)

    def test_macos_push_accounts_for_native_builds_without_changing_batched_estimates(self):
        batched = default_durations("darwin")
        push = default_durations("darwin", unbatched=True)
        native = "native_text::reductions_and_checked_remainder_match_vm"
        self.assertGreater(push[native], batched[native] + 10000)
        cases = [("it", name) for name in push] + [("it", "new"), ("lib", "new")]
        parts = [partition(cases, push, i, 16, default=True, platform="darwin") for i in range(1, 17)]
        self.assertCountEqual([test for part in parts for test in part], cases)

    def test_linux_push_separates_expensive_native_builds(self):
        name = "private_fields::nothing_else_tells_private_values_apart"
        self.assertGreater(default_durations("linux", unbatched=True)[name],
                           default_durations("linux")[name] + 7000)

    def test_default_shards_cover_every_name_and_reserve_extra_suite_time(self):
        for platform, count in (("linux", 11), ("darwin", 13), ("darwin", 16), ("win32", 16)):
            times = default_durations(platform)
            cases = [("it", name) for name in times] + [("lib", "new"), ("bin", "new")]
            parts = [partition(cases, times, i, count, default=True, platform=platform) for i in range(1, count + 1)]
            self.assertCountEqual([case for part in parts for case in part], cases)
            loads = [sum(times.get(name, 100) for _, name in part) for part in parts]
            ordinary = loads[:1] + loads[2:-1]
            self.assertLess(loads[-1], loads[1])
            self.assertLess(loads[1], min(ordinary))
            self.assertLess(max(ordinary) - min(ordinary), 5000)

    def test_inventory_rejects_unlisted_binaries_and_respects_ignored_cases(self):
        active = {"ignored": False, "filter-match": {"status": "matches"}}
        suite = {"status": "listed", "testcases": {"active": active, "ignored": dict(active, ignored=True)}}
        self.assertEqual(inventory({"it": suite}), [("it", "active")])
        with self.assertRaises(ValueError):
            inventory({"it": suite, "bin": {"status": "skipped"}})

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
