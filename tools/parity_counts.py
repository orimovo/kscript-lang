#!/usr/bin/env python3
"""Recount the totals in plans/parity from the rows.

Without --write, list the files whose totals are out of date and exit 1.
With --write, update them. A merge conflict made only of totals is replaced by
the new count. Any other conflict stops the script before it writes anything.
"""
import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "plans" / "parity"
STATES = ("✅", "🔨", "❌", "➖")
ROW = re.compile(r"\| (\d\d-\d{3}) \|")
AREA = re.compile(r"\| (\[[^\]]+\]\(([a-z0-9-]+\.md)\)) \|")
HEADER = re.compile(r"(\[All areas\]\(README\.md\)\. )\d+ of \d+ work\.")
TOTAL = "| **Total** |"
CONFLICT = re.compile(
    r"^<{7}[^\n]*\n(.*?)(?:^\|{7}[^\n]*\n.*?)?^={7}\n(.*?)^>{7}[^\n]*\n",
    re.M | re.S,
)


def key(line):
    """Name the total that a line holds, or None for any other line."""
    area = AREA.match(line)
    if area:
        return area[2]
    if line.startswith(TOTAL):
        return TOTAL
    if HEADER.match(line):
        return "header"
    return None


def resolve(text):
    """Keep one side of each conflict in which both sides hold the same totals."""

    def pick(found):
        ours, theirs = ([key(line) for line in side.splitlines()] for side in found.group(1, 2))
        if None in ours or ours != theirs:
            return found[0]
        return found[1]

    return CONFLICT.sub(pick, text)


def count(name, text):
    """Return features, works, partly, missing, dropped and high priority left."""
    total = [0] * 6
    for line in text.splitlines():
        found = ROW.match(line)
        if not found:
            continue
        cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", line)[1:-1]]
        state = next((i for cell in cells[1:] for i, mark in enumerate(STATES) if cell.startswith(mark)), None)
        if state is None:
            raise ValueError(f"{name}: row {found[1]} has no state")
        total[0] += 1
        total[1 + state] += 1
        total[5] += STATES[state] in ("🔨", "❌") and "high" in cells
    return total


def recount(root):
    """Return the new text of every file whose totals are out of date."""
    old = {path: path.read_text(encoding="utf-8") for path in sorted(root.glob("*.md"))}
    new = {path: resolve(text) for path, text in old.items()}
    for path, text in new.items():
        if re.search(r"^(<{7}|>{7})", text, re.M):
            raise ValueError(f"{path.name}: resolve the other conflicts first")

    readme = root / "README.md"
    lines = new[readme].split("\n")
    total = [0] * 6
    for index, line in enumerate(lines):
        area = AREA.match(line)
        if area:
            path = root / area[2]
            counts = count(path.name, new[path])
            total = [a + b for a, b in zip(total, counts)]
            lines[index] = f"| {area[1]} | " + " | ".join(map(str, counts)) + " |"
            header = rf"\g<1>{counts[1]} of {counts[0]} work."
            new[path] = HEADER.sub(header, new[path])
        elif line.startswith(TOTAL):
            lines[index] = f"{TOTAL} " + " | ".join(f"**{n}**" for n in total) + " |"
    new[readme] = "\n".join(lines)
    return {path: text for path, text in new.items() if text != old[path]}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--write", action="store_true", help="Update the files")
    write = parser.parse_args().write
    try:
        stale = recount(ROOT)
    except ValueError as error:
        sys.exit(str(error))
    for path, text in stale.items():
        if write:
            path.write_text(text, encoding="utf-8", newline="\n")
        print(f"{'Updated' if write else 'Out of date'}: plans/parity/{path.name}")
    if not stale:
        print("The totals match the rows")
    elif not write:
        sys.exit(1)


if __name__ == "__main__":
    main()
