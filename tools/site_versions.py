#!/usr/bin/env python3
"""The site's /v/ folder: what editors read to install a native release.

  python3 -B tools/site_versions.py --releases target/releases --output target/release-files

Downloads SHA256SUMS and kscript-ide.vsix of every release that tools/site_releases.py listed with
that extension. tools/docs_site.py --release-files DIR checks them again and writes, for each version
and for /v/latest/, the checksums, the extension and its language files, and /v/index.json. The
programs stay on the GitHub release: site/nginx/nginx.conf redirects to them, and SHA256SUMS names
their bytes.
"""
import argparse
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import re
import subprocess
import sys
from zipfile import BadZipFile, ZipFile

REPO = "orimovo/kscript-lang"
VERSION = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)")
SUMS, EXTENSION = "SHA256SUMS", "kscript-ide.vsix"
# FlowIDE before its native release asks for this name.
OLD_EXTENSION = "kscript-vscode.vsix"
PROGRAMS = tuple(f"kscript-{system}-{cpu}-dev.zip" for system in ("linux", "macos", "windows") for cpu in ("x64", "arm64"))
LANGUAGE_FILE = re.compile(r"extension/((?:package|snippets|language-configuration[\w-]*|[\w.-]+\.schema)\.json|(?:syntaxes|schemas)/[\w.-]+\.json)")
MAX_BYTES = 4 * 1024 * 1024
# C# releases whose files the server keeps under /v/. A FlowIDE from before its native release takes
# the highest version, so it stays on C#. A newer one leaves out versions above "latest". Remove this
# with the C# files, and before a native release reaches 0.65.3.
CSHARP = ("0.65.3", "0.66.0", "0.67.0", "0.67.1", "0.68.0", "0.68.1", "0.69.0", "0.69.1", "0.70.0", "0.71.0")


def order(version):
    return tuple(map(int, version.split(".")))


def checksums(text):
    """The SHA-256 of each file. A repeated or malformed line is refused."""
    found = {}
    for line in text.splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9][A-Za-z0-9._-]*)", line)
        if not match or match[2] in found:
            raise ValueError(f"Unexpected line in {SUMS}")
        found[match[2]] = match[1]
    return found


def release(sums, extension):
    """One version's files by name, once its extension matches its checksums."""
    listed = checksums(sums.decode("ascii"))
    missing = [name for name in (*PROGRAMS, EXTENSION) if name not in listed]
    if missing:
        raise ValueError(f"{SUMS} does not list {', '.join(missing)}")
    if sha256(extension).hexdigest() != listed[EXTENSION]:
        raise ValueError(f"{EXTENSION} does not match {SUMS}")
    files = {SUMS: sums, EXTENSION: extension, OLD_EXTENSION: extension}
    with ZipFile(BytesIO(extension)) as archive:
        entries = archive.infolist()
        if sum(entry.file_size for entry in entries) > MAX_BYTES:
            raise ValueError(f"{EXTENSION} is too large")
        for entry in entries:
            if match := LANGUAGE_FILE.fullmatch(entry.filename):
                files["languages/" + match[1]] = archive.read(entry)
    if "languages/package.json" not in files or not any(name.startswith("languages/syntaxes/") for name in files):
        raise ValueError(f"{EXTENSION} has no language files")
    return files


def pages(folder):
    """The site's files under /v/ from the downloaded releases. Nothing when there are none."""
    versions = sorted((path.name for path in Path(folder).iterdir() if VERSION.fullmatch(path.name)), key=order)
    files = {}
    for version in versions:
        try:
            read = {name: (Path(folder) / version / name).read_bytes() for name in (SUMS, EXTENSION)}
            found = release(read[SUMS], read[EXTENSION])
        except (OSError, ValueError, BadZipFile) as error:
            raise ValueError(f"Release {version}: {error}") from error
        for name, data in found.items():
            files[f"/v/{version}/{name}"] = data
            if version == versions[-1]:
                files[f"/v/latest/{name}"] = data
    if versions:
        if order(versions[-1]) >= order(CSHARP[0]):
            raise ValueError("Native versions reached the C# ones. Remove CSHARP from tools/site_versions.py")
        files["/v/index.json"] = json.dumps({"latest": versions[-1], "versions": [*versions, *CSHARP]}, separators=(",", ":")).encode()
    return files


def listed(releases):
    """The versions whose release has the editor extension, from the folder tools/site_releases.py wrote."""
    rows = (line.split("|")[0] for line in (releases / "releases.txt").read_text(encoding="utf-8").splitlines())
    return [v for v in rows if VERSION.fullmatch(v)
            and any(line.split("|")[1:2] == [EXTENSION] for line in (releases / f"files-{v}.txt").read_text(encoding="utf-8").splitlines())]


def fetch(releases, output):
    versions = listed(releases)
    output.mkdir(parents=True)
    for version in versions:
        subprocess.run(["gh", "release", "download", f"v{version}", "--repo", REPO, "--dir", str(output / version),
                        "--pattern", SUMS, "--pattern", EXTENSION], check=True, timeout=120)
    return versions


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--releases", required=True, type=Path, help="the folder tools/site_releases.py wrote")
    parser.add_argument("--output", required=True, type=Path, help="a new folder")
    args = parser.parse_args()
    try:
        print(json.dumps({"versions": fetch(args.releases, args.output)}))
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
