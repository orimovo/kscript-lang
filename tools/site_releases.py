#!/usr/bin/env python3
"""Turn GitHub's release list into the plain files the site's releases and download pages read.

  python3 -B tools/site_releases.py --fetch --output DIR      # needs the gh CLI and read access
  python3 -B tools/site_releases.py --input releases.json --output DIR

The release list is data from outside the repository, so everything here is checked and rebuilt
rather than copied: a tag must be vX.Y.Z, a file name plain, and every download link is built from
the tag and the name, never taken from the API. DIR gets releases.txt (version|date|long date|
pre-release), files-X.Y.Z.txt (label|name|size) and notes-X.Y.Z.md. The C# version's releases are
kept apart, as earlier.txt, files-cs-X.Y.Z.txt and notes-cs-X.Y.Z.md, so they never decide which
release is the latest. releases.json lists both, newest first, and is served at /assets/releases.json.
Without releases the pages say so. The C# list is optional: when that repository is private or gone,
its part of the pages is left out.
"""
import argparse
import json
import re
import subprocess
import sys
from datetime import datetime
from pathlib import Path

REPO = "orimovo/kscript-lang"
EARLIER = "orimovo/kscript"  # the C# version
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
    notes = re.sub(r"(?m)^\* ", "- ", notes)  # GitHub writes "*" lists, kscript/markdown reads "-"
    return notes.strip()[:NOTES_LIMIT]


def published(releases):
    """The releases with a vX.Y.Z tag that are not drafts, with when each was published."""
    for release in releases:
        match = TAG.fullmatch(release.get("tag_name") or "")
        if match and not release.get("draft"):
            yield match, datetime.strptime(release["published_at"], "%Y-%m-%dT%H:%M:%SZ"), release


def assets(release):
    """The (name, size) of each release file the site lists."""
    for asset in release.get("assets", []):
        name = asset.get("name") or ""
        if NAME.fullmatch(name) and not name.startswith("kscript-runtime-"):
            yield name, int(asset.get("size", 0))


def pages(releases, output, index, prefix):
    """Write one repository's list and each release's files and notes."""
    rows = []
    for match, when, release in published(releases):
        version = ".".join(match.groups())
        rows.append((tuple(map(int, match.groups())), version, when, bool(release.get("prerelease"))))
        files = [(label(name), name, size(count)) for name, count in assets(release)]
        # The installers first, then the archives, then the checksums.
        files.sort(key=lambda f: ("installer" not in f[0], f[0] == "Checksums", f[0].lower()))
        (output / f"files-{prefix}{version}.txt").write_text("".join(f"{a}|{b}|{c}\n" for a, b, c in files), encoding="utf-8")
        (output / f"notes-{prefix}{version}.md").write_text(tidy(release.get("body")) + "\n", encoding="utf-8")
    rows.sort(reverse=True)
    (output / index).write_text(
        "".join(f"{v}|{w:%Y-%m-%d}|{w:%B} {w.day}, {w.year}|{int(pre)}\n" for _, v, w, pre in rows), encoding="utf-8")
    return len(rows)


def history(repositories):
    """Every release as data, newest first, in the shape the original site's releases.json had."""
    found = []
    for repository, releases in repositories:
        for match, when, release in published(releases):
            tag = match[0]
            found.append((when, {
                "tag": tag, "version": tag[1:], "name": str(release.get("name") or tag),
                "prerelease": bool(release.get("prerelease")), "published_at": release["published_at"],
                "notes": str(release.get("body") or ""),
                "files": [{"name": name, "size": count,
                           "url": f"https://github.com/{repository}/releases/download/{tag}/{name}"}
                          for name, count in assets(release)],
            }))
    return [entry for _, entry in sorted(found, key=lambda item: item[0], reverse=True)]


def convert(releases, output, earlier=()):
    output.mkdir(parents=True, exist_ok=True)
    count = pages(releases, output, "releases.txt", "")
    pages(earlier, output, "earlier.txt", "cs-")
    (output / "releases.json").write_text(
        json.dumps(history([(REPO, releases), (EARLIER, earlier)]), ensure_ascii=False) + "\n", encoding="utf-8")
    return count


class ListError(Exception):
    """GitHub did not list a repository's releases."""


def fetch(repository):
    done = subprocess.run(["gh", "api", f"repos/{repository}/releases?per_page=100", "--paginate", "--slurp"],
                          capture_output=True, text=True, timeout=120)
    if done.returncode:
        raise ListError(f"Could not list the releases of {repository}: " + (done.stderr.strip().splitlines() or ["no reason given"])[-1][:200])
    return [release for page in json.loads(done.stdout) for release in page]


def fetch_all():
    """The releases, which are needed, and the C# version's, which are not."""
    releases = fetch(REPO)
    try:
        return releases, fetch(EARLIER)
    except ListError as error:
        print(f"{error}. The site leaves them out", file=sys.stderr)
        return releases, []


def load(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--input", help="a release list saved from the GitHub API")
    parser.add_argument("--earlier-input", help="the C# version's release list, saved the same way")
    parser.add_argument("--fetch", action="store_true", help="list both repositories' releases with the gh CLI")
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if bool(args.input) == args.fetch or (args.fetch and args.earlier_input):
        sys.exit("Give either --input or --fetch")
    if args.fetch:
        try:
            releases, earlier = fetch_all()
        except ListError as error:
            sys.exit(str(error))
    else:
        releases, earlier = load(args.input), load(args.earlier_input) if args.earlier_input else []
    print(json.dumps({"releases": convert(releases, args.output, earlier)}))


if __name__ == "__main__":
    main()
