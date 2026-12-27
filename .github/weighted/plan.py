"""Compare four and eight weighted workers on the exact same Linux host binaries."""
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys
from xml.etree import ElementTree

ROOT = Path(__file__).parent
SHARDS = {"four": 4, "weighted": 8, "warm": 8}
ARCHIVE = ["--archive-file", "bundle/tests.tar.zst", "--extract-to", ".", "--extract-overwrite"]


def plan():
    # Durations over 200ms from run 52134128383. New and short cases cost 100ms.
    weights = {}
    for row in (ROOT / "times.tsv").read_text().splitlines():
        ms, name = row.split("\t")
        weights[name] = int(ms)
    suites = json.loads(subprocess.check_output(
        ["cargo", "nextest", "list", *ARCHIVE, "--message-format", "json"]
    ))["rust-suites"]
    cases = sorted((binary, name) for binary, suite in suites.items()
                   for name, case in suite["testcases"].items()
                   if case["filter-match"]["status"] == "matches")
    if not cases:
        raise SystemExit("Empty inventory")
    # --exact matches across binaries, so always keep namesakes together.
    groups = Counter(name for _, name in cases)
    costs = {name: weights.get(name, 100 * count) for name, count in groups.items()}
    assignments = {}
    for mode, count in SHARDS.items():
        loads = [0] * count
        assignments[mode] = {}
        for name in sorted(groups, key=lambda x: (-costs[x], x)):
            index = loads.index(min(loads))
            loads[index] += costs[name]
            assignments[mode][name] = index + 1
        print(mode, len(cases), "tests. Predicted summed milliseconds:", loads)
    Path("bundle/plan.json").write_text(json.dumps(dict(cases=cases, assignments=assignments)))


def run(mode, shard):
    plan = json.loads(Path("bundle/plan.json").read_text())
    names = [name for name, index in plan["assignments"][mode].items() if index == shard]
    if not names:
        raise SystemExit("Empty partition")
    selection = ["--", "--exact", *names]
    sys.exit(subprocess.call(["cargo", "nextest", "run", *ARCHIVE, "--no-fail-fast", *selection]))


def verify():
    plan = json.loads(Path("results/inventory/plan.json").read_text())
    expected = Counter(map(tuple, plan["cases"]))
    for mode in SHARDS:
        seen = Counter()
        for shard in range(1, SHARDS[mode] + 1):
            path = Path(f"results/report-{mode}-{shard}/junit.xml")
            tests = ElementTree.parse(path).findall(".//testcase")
            if not tests:
                raise SystemExit(f"No results in {path}")
            for test in tests:
                name = test.attrib["name"]
                if any(test.find(tag) is not None for tag in ("skipped", "error", "failure", "flakyFailure", "flakyError")):
                    raise SystemExit(f"{path}: {name} did not pass cleanly")
                if plan["assignments"][mode][name] != shard:
                    raise SystemExit(f"Wrong assignment: {name}")
                seen[test.attrib["classname"], name] += 1
        if seen != expected:
            raise SystemExit(f"{mode}: missing {expected - seen}, extra {seen - expected}")
        print(mode, sum(seen.values()), "passed, inventory identical")


if __name__ == "__main__":
    if sys.argv[1] == "plan":
        plan()
    elif sys.argv[1] == "verify":
        verify()
    else:
        run(sys.argv[1], int(sys.argv[2]))
