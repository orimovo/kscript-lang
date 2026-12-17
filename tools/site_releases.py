#!/usr/bin/env python3
"""Turn GitHub's release list into the plain files the site's releases and download pages read.

  python3 -B tools/site_releases.py --fetch --output DIR      # needs the gh CLI and read access
  python3 -B tools/site_releases.py --input releases.json --output DIR

The release list is data from outside the repository, so everything here is checked and rebuilt
rather than copied: a tag must be vX.Y.Z, a file name plain, and every download link is built from
the tag and the name, never taken from the API. DIR gets releases.txt (version|date|long date|
pre-release), files-X.Y.Z.txt (label|name|size) and notes-X.Y.Z.md. Without releases the pages say so.
"""
import argparse
import json
import re
import subprocess
import sys
from datetime import datetime
from pathlib import Path

REPO = "orimovo/kscript-lang"
TAG = re.compile(r"v(\d+)\.(\d+)\.(\d+)")
NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,127}")
NOTES_LIMIT = 8000  # kscript/markdown renders at most 8192 characters
SYSTEMS = {"macos": "macOS", "windows": "Windows", "linux": "Linux"}
CPUS = {"arm64": "Arm64", "x64": "x64"}
PROFILES = {"dev": "developer", "prod": "production"}


def label(name):
    """A readable name for a release file: its system, CPU and profile when the name has them."""
    if name == "SHA256SUMS":
        return "Checksums"
    match = re.fullmatch(r"kscript-(setup-)?(macos|windows|linux)-(arm64|x64)-(dev|prod)(\.exe|\.zip)?", name)
    if not match:
        return name
    system = SYSTEMS[match[2]]
    cpu = "Apple silicon" if (match[2], match[3]) == ("macos", "arm64") else "Intel" if (match[2], match[3]) == ("macos", "x64") else CPUS[match[3]]
    kind = "installer" if match[1] else "archive"
    return f"{system} {cpu} {PROFILES[match[4]]} {kind}"


def size(count):
    return f"{count / 1048576:.1f} MB" if count >= 1048576 else f"{max(count, 1) / 1024:.0f} KB"


def tidy(notes):
    """Release notes as the site shows them: headings one level down, GitHub's credits dropped."""
    notes = (notes or "").replace("\r\n", "\n").replace("\r", "\n").replace("\x00", "")
    notes = re.sub(r" by @[\w-]+ in https://github\.com/[^\s)]+/pull/\d+", "", notes)
    notes = re.sub(r"(?m)^\*\*Full Changelog\*\*:.*$", "", notes)
    notes = re.sub(r"(?m)^(#{1,5}) ", r"#\1 ", notes)
    return notes.strip()[:NOTES_LIMIT]


def convert(releases, output):
    output.mkdir(parents=True, exist_ok=True)
    rows = []
    for release in releases:
        match = TAG.fullmatch(release.get("tag_name") or "")
        if not match or release.get("draft"):
            continue
        version = ".".join(match.groups())
        when = datetime.strptime(release["published_at"], "%Y-%m-%dT%H:%M:%SZ")
        rows.append((tuple(map(int, match.groups())), version, when, bool(release.get("prerelease"))))
        files = []
        for asset in release.get("assets", []):
            name = asset.get("name") or ""
            if NAME.fullmatch(name) and not name.startswith("kscript-runtime-"):
                files.append((label(name), name, size(int(asset.get("size", 0)))))
        # The installers first, then the archives, then the checksums.
        files.sort(key=lambda f: ("installer" not in f[0], f[0] == "Checksums", f[0].lower()))
        (output / f"files-{version}.txt").write_text("".join(f"{a}|{b}|{c}\n" for a, b, c in files), encoding="utf-8")
        (output / f"notes-{version}.md").write_text(tidy(release.get("body")) + "\n", encoding="utf-8")
    rows.sort(reverse=True)
    (output / "releases.txt").write_text(
        "".join(f"{v}|{w:%Y-%m-%d}|{w:%B} {w.day}, {w.year}|{int(pre)}\n" for _, v, w, pre in rows), encoding="utf-8")
    return len(rows)


def fetch():
    done = subprocess.run(["gh", "api", f"repos/{REPO}/releases?per_page=100", "--paginate", "--slurp"],
                          capture_output=True, text=True, timeout=120)
    if done.returncode:
        sys.exit("Could not list the releases: " + done.stderr.strip().splitlines()[-1][:200] if done.stderr.strip() else "Could not list the releases")
    return [release for page in json.loads(done.stdout) for release in page]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--input", help="a release list saved from the GitHub API")
    parser.add_argument("--fetch", action="store_true", help="list the releases with the gh CLI")
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if bool(args.input) == args.fetch:
        sys.exit("Give either --input or --fetch")
    releases = fetch() if args.fetch else json.loads(Path(args.input).read_text(encoding="utf-8"))
    print(json.dumps({"releases": convert(releases, args.output)}))


if __name__ == "__main__":
    main()
