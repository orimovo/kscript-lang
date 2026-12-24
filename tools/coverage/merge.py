"""Merge lcov files by line: merge.py OUT FILES... Prints a table per source file.

A line counts as covered when any binary of any feature set ran it. A line is
counted at all when any binary has code for it."""
import collections
import gzip
import json
import pathlib
import re
import sys

out = pathlib.Path(sys.argv[1])
hits = collections.defaultdict(lambda: collections.defaultdict(collections.Counter))
for name in sys.argv[2:]:
    path = pathlib.Path(name)
    kind = re.search(r"\.(unit|cli)-", path.name)[1]
    source = None
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt") as file:
        for line in file:
            if line.startswith("SF:"):
                source = line[3:].strip().split("/kscript-lang/kscript-lang/")[-1]
            elif line.startswith("DA:") and source:
                number, count = line[3:].split(",")[:2]
                hits[source][int(number)][kind] += int(count)
rows = []
for source, lines in hits.items():
    total = len(lines)
    row = {
        "file": source,
        "lines": total,
        "covered": sum(1 for c in lines.values() if sum(c.values())),
        "cli": sum(1 for c in lines.values() if c["cli"]),
        "unit": sum(1 for c in lines.values() if c["unit"]),
        "missed": sorted(n for n, c in lines.items() if not sum(c.values())),
    }
    row["percent"] = round(100 * row["covered"] / total, 1)
    rows.append(row)
rows.sort(key=lambda r: r["percent"])
out.write_text(json.dumps(rows))
is_test = lambda name: name.startswith("tests/") or "/tests/" in name or name.endswith("/tests.rs")
for label, part in (("PRODUCT", [r for r in rows if not is_test(r["file"])]), ("TESTS", [r for r in rows if is_test(r["file"])])):
    total, covered = sum(r["lines"] for r in part), sum(r["covered"] for r in part)
    print(f"{label} {covered}/{total} {100 * covered / total:.2f}%")
print("percent covered lines cli unit file")
for r in rows:
    print(f"{r['percent']:6.1f} {r['covered']:6d} {r['lines']:6d} {r['cli']:6d} {r['unit']:6d} {r['file']}")
