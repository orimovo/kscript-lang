"""Assign the Linux host tests by duration and check the partition against JUnit."""
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys
from xml.etree import ElementTree


def durations():
    # Summed milliseconds by exact name from Actions run 52134128383.
    # Store just the slower cases. A stale or missing estimate affects placement only.
    times = {}
    for row in Path(__file__).with_name("host_times.tsv").read_text().splitlines():
        ms, name = row.split("\t")
        times[name] = int(ms)
    return times


def partition(cases, times, shard, count):
    if not 1 <= shard <= count:
        raise ValueError("Invalid host shard")
    # --exact selects a name across all binaries. Keep those cases together.
    groups = Counter(name for _, name in cases)
    costs = {name: times.get(name, 100 * copies) for name, copies in groups.items()}
    loads = [0] * count
    names = set()
    for name in sorted(groups, key=lambda key: (-costs[key], key)):
        index = loads.index(min(loads))
        loads[index] += costs[name]
        if index + 1 == shard:
            names.add(name)
    if not names:
        raise ValueError("Empty host shard")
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


def main(shard, count, *build):
    # Discover from the actual archive or the identical local build. Never mix a
    # count-based fallback with weighted workers if a download fails.
    listing = subprocess.check_output(["cargo", "nextest", "list", *build, "--message-format", "json"])
    suites = json.loads(listing)["rust-suites"]
    cases = [(binary, name) for binary, suite in suites.items()
             for name, case in suite["testcases"].items() if case["filter-match"]["status"] == "matches"]
    expected = partition(cases, durations(), int(shard), int(count))
    names = sorted({name for _, name in expected})
    report = Path("target/nextest/default/junit.xml")
    report.unlink(missing_ok=True)
    subprocess.run(["cargo", "nextest", "run", *build, "--no-fail-fast", "--", "--exact", *names], check=True)
    verify(expected, report)
    print(f"Host shard {shard}/{count} verified {len(expected)} of {len(cases)} tests")


if __name__ == "__main__":
    main(*sys.argv[1:])
