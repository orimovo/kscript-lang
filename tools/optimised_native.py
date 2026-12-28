"""Schedule the Sunday -O suites with the checked-out Scurry tools."""
import csv
import json
from pathlib import Path
import subprocess
import sys


def estimates(suite, inventory, measured, platform=sys.platform):
    # Run 52326998624, attempt 1. Whole seconds for tests taking >=60 s
    # anywhere, and the mean for the rest. Only used until verified timings
    # are available. Never use historical test names to select coverage.
    with Path(__file__).with_name("optimised_times.tsv").open(encoding="utf-8") as table:
        seed = {row["test"]: int(row[platform]) for row in csv.DictReader(table, delimiter="\t")
                if row["suite"] == suite and row[platform]}
    return {key: measured.get(key, seed.get(key, seed["*"])) for key in inventory}


def main(command, *args):
    root = Path("target/native")
    bundle = root / "bundle"
    bundle.mkdir(parents=True, exist_ok=True)
    scurry = Path("target/scurry").resolve()
    sys.path.insert(0, str(scurry))
    import history
    import schedule

    inventory = bundle / "inventory.json"
    plan = bundle / "plan.json"
    if command == "plan":
        suite, workers = args
        subprocess.run([sys.executable, scurry / "nextest.py", "discover", "tests.tar.zst", inventory], check=True)
        measured = schedule.read_times(history.predict(root, {}))
        weights = estimates(suite, schedule.read(inventory), measured)
        (bundle / "priority.json").write_text(json.dumps(weights), encoding="utf-8")
        config = bundle / "config.json"
        config.write_text('{"history":"priority.json"}', encoding="utf-8")
        subprocess.run([sys.executable, scurry / "schedule.py", "plan", config, inventory, workers, plan], check=True)
    elif command == "verify":
        timings = schedule.verify(schedule.read(inventory), schedule.read(plan), root / "results")
        history.learn(root, {}, timings)
        print(f"Verified {len(timings)} successful tests")
    else:
        raise ValueError("expected plan or verify")


if __name__ == "__main__":
    main(*sys.argv[1:])
