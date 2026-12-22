"""Record what one GitHub Actions CI run measured and which platforms it covered.

Reads job results and the performance job logs with `gh`, so it needs a signed-in
`gh` and costs nothing on a public repository. Failed jobs are recorded as failed.
"""
import argparse
import json
from pathlib import Path
import re
import subprocess as sp
import sys

REPOSITORY = "orimovo/kscript-lang"
ROW = re.compile(r"\| (.+?) \| ([0-9.]+) \| ([0-9.]+) \| (pass|fail) \|\s*$")


def gh(*args):
    return sp.check_output(["gh", *args, "-R", REPOSITORY], text=True, timeout=300)


def budgets(log):
    return [{"metric": m[1], "value": float(m[2]), "ceiling": float(m[3]), "result": m[4]}
            for m in map(ROW.search, log.splitlines()) if m]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=int, help="ci.yml run id")
    parser.add_argument("--output", type=Path, required=True, help="new JSON file")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("--output must be a new file")
    run = json.loads(gh("run", "view", str(args.run), "--json", "headSha,conclusion,createdAt,jobs"))
    report = {"run": args.run, "revision": run["headSha"], "conclusion": run["conclusion"],
              "createdAt": run["createdAt"],
              "jobs": {job["name"]: job["conclusion"] for job in run["jobs"]}, "budgets": {}}
    for job in run["jobs"]:
        if job["name"].startswith("performance"):
            report["budgets"][job["name"]] = budgets(gh("run", "view", "--job", str(job["databaseId"]), "--log"))
    args.output.write_text(json.dumps(report, separators=(",", ":")) + "\n", encoding="utf-8")
    for name, conclusion in report["jobs"].items():
        print(conclusion, name)
    for name, rows in report["budgets"].items():
        print(name, len(rows), "metrics,", sum(r["result"] == "fail" for r in rows), "over budget")
    return 0 if all(report["budgets"].values()) else 1


if __name__ == "__main__":
    sys.exit(main())
