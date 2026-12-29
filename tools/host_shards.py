"""Assign host and default tests by duration and check the partition against JUnit."""
from collections import Counter
import csv
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from xml.etree import ElementTree


def durations(platform=sys.platform):
    # Summed milliseconds by name. Windows baseline from run 52148706085,
    # Linux estimates from run 52134128383. For recent Windows and default
    # estimates see progress/2026-12-28-frontend-scheduling.md and
    # progress/2026-12-29-windows-host-offsets.md.
    filename = "windows_host_times.tsv" if platform == "win32" else "host_times.tsv"
    # Store just the slower cases. A stale or missing estimate affects placement only.
    times = {}
    for row in Path(__file__).with_name(filename).read_text().splitlines():
        ms, name = row.split("\t")
        times[name] = int(ms)
    return times


def default_durations(platform=sys.platform, *, unbatched=False):
    # Runs 52157509268, 52159805483, 52163113557. For each OS sum PASS ms
    # per name through the first frontend-default summary on each worker.
    # Average across runs and keep names averaging >= 2 s on any OS.
    with Path(__file__).with_name("default_times.tsv").open(newline="") as table:
        times = {row["name"]: int(row[platform]) for row in csv.DictReader(table, delimiter="\t")
                 if int(row[platform]) > 0}
    if platform == "darwin" and unbatched:
        # See progress/2026-12-29-macos-push-times.md for the replay and input runs.
        times.update({
            "ctrl_c::a_finally_has_five_seconds_and_a_second_signal_ends_at_once": 21333,
            "derived_types::another_file_derives_a_private_set_field_with_its_mark": 32626,
            "generic_graph_blocks::what_the_library_builds_is_checked_against_the_wanted_type": 10186,
            "model_filters::a_condition_takes_no_model_from_an_earlier_call": 10193,
            "model_filters::a_variable_keeps_one_model": 20989,
            "native_text::reductions_and_checked_remainder_match_vm": 41189,
            "refinements::escaped_punctuation_in_classes_is_literal_and_anchors_are_places": 38884,
            "refinements::mapping_flags_run_before_checks_on_both_backends": 28023,
        })
    if platform == "win32" and unbatched:
        # Median push times differing by at least 30s from the batched estimates.
        # See progress/2026-12-29-windows-push-times.md.
        times.update({
            "struct_unions::a_value_checked_as_another_struct_is_no_longer_the_member": 80007,
            "large_values::one_operation_asks_before_it_takes_the_memory": 62144,
            "field_rules::every_boundary_runs_the_rules": 60993,
            "tagged_enums::implicit_checks_reject_a_map_that_only_looks_like_a_variant": 41961,
        })
    return times


# Both read the same site, exported once under a per-worker lock.
SITE_TESTS = (
    "docs::host::library_pages_match_describe",
    "docs_drift::kscript_blocks_are_coloured_from_the_editor_grammar",
)


def partition(cases, times, shard, count, *, default=False, platform=sys.platform):
    if not 1 <= shard <= count:
        raise ValueError("Invalid shard")
    # --exact selects a name across all binaries. Keep those cases together.
    groups = Counter(name for _, name in cases)
    costs = {name: times.get(name, 100 * copies) for name, copies in groups.items()}
    first, second = SITE_TESTS
    share = first in costs and second in costs
    if share:
        costs[first] += costs.pop(second)
    loads = [0] * count
    if default:
        # Measured extra seconds outside the default suite for worker 2
        # (meter) and the last worker (formatter and examples). Convert
        # to aggregate test milliseconds and cap for small inventories.
        slots, meter, formatter = {"darwin": (3, 6, 32), "win32": (4, 10, 29)}.get(platform, (4, 2, 19))
        cap = sum(costs.values()) // (2 * count)
        if count > 2:
            loads[1] = min(meter * slots * 1000, cap)
        loads[-1] = min(formatter * slots * 1000, cap)
    elif platform == "win32" and count in (8, 10):
        # Median seconds for each worker's preceding offline catalogue tests,
        # converted to test milliseconds at four slots. Leave room for the
        # largest group so even a small, skewed inventory uses all workers.
        offline = ((1, 4, 1, 6, 1, 14, 3, 21) if count == 8 else
                   (1, 14, 3, 5, 1, 1, 1, 21, 1, 2))
        cap = max(0, sum(costs.values()) // count - max(costs.values(), default=0))
        loads = [min(seconds * 4000, cap) for seconds in offline]
    names = set()
    for name in sorted(costs, key=lambda key: (-costs[key], key)):
        index = loads.index(min(loads))
        loads[index] += costs[name]
        if index + 1 == shard:
            names.add(name)
            if share and name == first:
                names.add(second)
    if not names:
        raise ValueError("Empty shard")
    return [case for case in cases if case[1] in names]


def verify(expected, report):
    seen = Counter()
    for case in ElementTree.parse(report).iter("testcase"):
        if any(case.find(tag) is not None for tag in ("skipped", "error", "failure")):
            raise ValueError(f"Test did not pass: {case.attrib['name']}")
        seen[case.attrib["classname"], case.attrib["name"]] += 1
    wanted = Counter(expected)
    if seen != wanted:
        raise ValueError(f"Missing tests: {wanted - seen}, extra tests: {seen - wanted}")


def batches(names, platform=sys.platform):
    # Keep space for the executable and build arguments under Windows'
    # 32,767 UTF-16 unit process limit. Never split a name across binaries.
    if platform == "win32" and len(subprocess.list2cmdline(names).encode("utf-16-le")) > 60000:
        if len(names) == 1:
            raise ValueError("Test name exceeds the Windows command limit")
        middle = len(names) // 2
        yield from batches(names[:middle], platform)
        yield from batches(names[middle:], platform)
    else:
        yield names


def priorities(names, times):
    """Give the next free nextest slot a long case first, without changing selection."""
    # Unknown or unusual names keep their normal priority. Only literal Rust
    # paths belong in the generated filter. Project isolation rules take precedence.
    lines = []
    for name in names:
        if times.get(name, 0) > 0 and re.fullmatch(r"[a-zA-Z0-9_:]+", name):
            level = min(100, (times[name] + 999) // 1000)
            lines.extend(["[[profile.default.overrides]]", f"filter = 'test(={name})'",
                          f"priority = {level}", ""])
    return "\n".join(lines)


def inventory(suites):
    cases = []
    for binary, suite in suites.items():
        if suite["status"] != "listed":
            raise ValueError(f"Cannot enumerate {binary}")
        for name, case in suite["testcases"].items():
            if not case["ignored"] and case["filter-match"]["status"] == "matches":
                cases.append((binary, name))
    return cases


def main(shard, count, *build, default=False):
    # Discover from the actual archive or the identical local build. Never mix a
    # count-based fallback with weighted workers if a download fails.
    listing = subprocess.check_output(["cargo", "nextest", "list", *build, "--message-format", "json"])
    cases = inventory(json.loads(listing)["rust-suites"])
    # Archive and local fallback workers must agree, even when only some
    # downloads fail. The batch environment is set only for archived suites.
    unbatched = (os.getenv("GITHUB_EVENT_NAME") == "push"
                 and not os.getenv("GITHUB_REF", "").startswith("refs/heads/mergify/merge-queue/"))
    times = default_durations(unbatched=unbatched) if default else durations()
    expected = partition(cases, times, int(shard), int(count), default=default)
    names = sorted({name for _, name in expected})
    report = Path("target/nextest/default/junit.xml")
    config = Path("target/shard-priority.toml").resolve()
    config.write_text(priorities(names, times), encoding="utf-8")
    # On Windows front-load heavy names even across command-length batches.
    names.sort(key=lambda name: -times.get(name, 0))
    for batch in batches(names):
        report.unlink(missing_ok=True)
        subprocess.run(["cargo", "nextest", "run", *build, "--no-fail-fast",
                        "--tool-config-file", f"scurry:{config}", "--", "--exact", *batch], check=True)
        selected = set(batch)
        verify([case for case in expected if case[1] in selected], report)
    suite = "Default" if default else "Host"
    print(f"{suite} shard {shard}/{count} verified {len(expected)} of {len(cases)} tests")


if __name__ == "__main__":
    if sys.argv[1] == "--default":
        main(*sys.argv[2:], default=True)
    else:
        main(*sys.argv[1:])
