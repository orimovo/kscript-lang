"""Merge lcov files by line: merge.py OUT FILES... Prints what a person should look at.

A line counts as covered when any binary of any feature set ran it. A line is
counted at all when any binary has code for it. A covered line is not a tested
one: a wrong result in it can still go unseen. So this gates nothing."""
import collections
import gzip
import json
import os
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
LOW = 85
REFUSAL = re.compile(r"\bErr\(|\"KS_[A-Z0-9_]+\"")


def is_test(name):
    return name.startswith("tests/") or "/tests/" in name or name.endswith("/tests.rs")


def merge(files):
    """Per source file: how many lines there are, how many ran, and which never did."""
    hits = collections.defaultdict(lambda: collections.defaultdict(collections.Counter))
    for path in map(pathlib.Path, files):
        kind = re.search(r"\.(unit|cli)-", path.name)[1]
        source = None
        with (gzip.open if path.suffix == ".gz" else open)(path, "rt") as file:
            for line in file:
                if line.startswith("SF:"):
                    source = line[3:].strip().split("/kscript-lang/kscript-lang/")[-1]
                elif line.startswith("DA:") and source:
                    number, count = line[3:].split(",")[:2]
                    hits[source][int(number)][kind] += int(count)
    rows = []
    for source, lines in hits.items():
        covered = sum(1 for c in lines.values() if sum(c.values()))
        rows.append({"file": source, "lines": len(lines), "covered": covered,
                     "cli": sum(1 for c in lines.values() if c["cli"]),
                     "unit": sum(1 for c in lines.values() if c["unit"]),
                     "missed": sorted(n for n, c in lines.items() if not sum(c.values())),
                     "percent": round(100 * covered / len(lines), 1)})
    return sorted(rows, key=lambda r: (r["percent"], r["file"]))


def refusals(row, root=ROOT):
    """The lines of a file that refuse something and that no test reached."""
    source = root / row["file"]
    text = source.read_text(encoding="utf-8").splitlines() if source.is_file() else []
    return [n for n in row["missed"] if n <= len(text) and REFUSAL.search(text[n - 1])]


def report(rows, root=ROOT):
    product = [r for r in rows if not is_test(r["file"])]
    lines, covered = (sum(r[key] for r in product) for key in ("lines", "covered"))
    low = [r for r in product if r["percent"] < LOW]
    never = [(r["file"], refusals(r, root)) for r in product]
    never = [(file, found) for file, found in sorted(never) if found]
    return "\n".join([
        "## Line coverage of the Rust tests", "",
        f"{covered:,} of {lines:,} lines ran: {100 * covered / max(lines, 1):.1f}%. A line that ran can still be wrong unseen.", "",
        f"### Files below {LOW}%", "", "| File | Lines | Ran |", "| --- | ---: | ---: |",
        *(f"| {r['file']} | {r['lines']} | {r['percent']}% |" for r in low), "",
        f"### Refusals that no test reached: {sum(len(found) for _, found in never)}", "",
        "| File | Lines |", "| --- | --- |",
        *(f"| {file} | {', '.join(map(str, found))} |" for file, found in never), ""])


if __name__ == "__main__":
    rows = merge(sys.argv[2:])
    pathlib.Path(sys.argv[1]).write_text(json.dumps(rows))
    text = report(rows)
    print(text)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(text)
