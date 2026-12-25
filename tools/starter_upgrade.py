"""The starters of the last KScript release, moved to this build with `lib update`.

  starter_upgrade.py --new KSCRIPT [--old KSCRIPT]

The libraries of this build are those of KSCRIPT_CATALOG. Without --old the
development archive of the last release is downloaded from GitHub and checked
against its SHA256SUMS. Its starters are made with the libraries beside it.
"""
import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile
import urllib.request
from zipfile import ZipFile

from catalogue import checksums

REPOSITORY = "https://github.com/orimovo/kscript-lang"
CATALOG = "kscript-libraries-v1.json"
TAG = re.compile(r"refs/tags/v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
BESIDE = ("kscript", CATALOG, "kscript-ide.vsix", "kscript-registry-v1.json",
          "kscript-registry-v1.sig")
STARTERS = {"web": ["--web"], "fullstack": ["--fullstack"], "api": ["--api"], "app": [],
            "issues": ["--issues"], "desktop": ["--desktop"]}
# A release may come before windows did.
MAY_BE_MISSING = {"desktop"}
# Starters whose own code no longer compiles with the new libraries. `lib update`
# has to say so. Each entry is a release and a starter, so it ends with the next.
NEEDS_CODE = {("0.16.0", "issues")}


def last_release(refs):
    """The highest X.Y.Z among the lines of `git ls-remote --tags`."""
    found = [tuple(map(int, match.groups())) for line in refs.splitlines()
             if (match := TAG.search(line))]
    if not found:
        raise ValueError("No release tag")
    return ".".join(map(str, max(found)))


def archive_name(system, machine):
    system = {"Linux": "linux", "Darwin": "macos"}[system]
    machine = {"x86_64": "x64", "AMD64": "x64", "aarch64": "arm64", "arm64": "arm64"}[machine]
    return f"kscript-{system}-{machine}-dev.zip"


def fetch(url, limit):
    request = urllib.request.Request(url, headers={"User-Agent": "kscript-starter-upgrade"})
    with urllib.request.urlopen(request, timeout=120) as response:
        data = response.read(limit + 1)
    if not 0 < len(data) <= limit:
        raise ValueError(f"Missing or oversized {url}")
    return data


def released(folder):
    """The `kscript` of the last release and its version."""
    refs = subprocess.check_output(["git", "ls-remote", "--tags", REPOSITORY], text=True, timeout=60)
    version = last_release(refs)
    base = f"{REPOSITORY}/releases/download/v{version}"
    name = archive_name(platform.system(), platform.machine())
    sums = checksums(fetch(f"{base}/SHA256SUMS", 65536))
    data = fetch(f"{base}/{name}", 64 * 1024 * 1024)
    if sha256(data).hexdigest() != sums.get(name):
        raise ValueError(f"{name} of v{version} does not match SHA256SUMS")
    return unpack(data, folder), version


def unpack(data, folder):
    """The files that the released kscript reads beside itself, by name."""
    with ZipFile(BytesIO(data)) as archive:
        # A signed release has the signature of its catalogue there too.
        present = [member for member in BESIDE if member in archive.namelist()]
        if not {"kscript", CATALOG} <= set(present):
            raise ValueError("The release archive has no kscript with a catalogue")
        for member in present:
            (folder / member).write_bytes(archive.read(member))
    (folder / "kscript").chmod(0o755)
    return folder / "kscript"


class Project:
    def __init__(self, kscript, folder, home, catalogue):
        self.kscript, self.folder = kscript, folder
        self.env = {key: value for key, value in os.environ.items()
                    if not key.startswith("KSCRIPT_")}
        self.env["KSCRIPT_HOME"] = str(home)
        if catalogue:
            self.env["KSCRIPT_CATALOG"] = str(catalogue)

    def run(self, *args):
        """The exit code and the JSON reply."""
        done = subprocess.run([str(self.kscript), *args], cwd=self.folder, env=self.env,
                              capture_output=True, text=True, timeout=600)
        try:
            return done.returncode, json.loads(done.stdout)
        except ValueError:
            raise ValueError(f"kscript {' '.join(args)}: {done.stdout[-2000:]}{done.stderr[-2000:]}")

    def result(self, *args):
        code, reply = self.run(*args)
        problems = reply.get("diagnostics") or reply.get("result", {}).get("diagnostics")
        if code or problems:
            raise ValueError(f"kscript {' '.join(args)}: {json.dumps(problems or reply)[:3000]}")
        return reply["result"]


def upgrade(new, needs_code):
    """What `lib update` owes a project of the last release."""
    code, reply = new.run("lib", "update")
    says_yes = code == 0 and reply["result"]["compiles"] is True
    if says_yes == needs_code:
        raise ValueError(f"lib update: expected {'no' if needs_code else 'yes'}, "
                         f"got {json.dumps(reply)[:3000]}")
    done = new.result("lib", "update", "--anyway")
    stayed = [item for item in done["kept"] if item["reason"] != "current"]
    if stayed:
        raise ValueError(f"lib update left starter libraries behind: {stayed}")
    if needs_code:
        if not new.run("lock")[0]:
            raise ValueError("lib update said no, and the project locks: end its NEEDS_CODE entry")
        return "libraries updated, its own code needs changes"
    new.result("lock")
    new.result("check", "--locked")
    if new.result("test")["failed"]:
        raise ValueError("Tests of the starter fail")
    return "updated, checks and passes its tests"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--new", type=Path, required=True)
    parser.add_argument("--old", type=Path)
    args = parser.parse_args(argv)
    catalogue = os.environ.get("KSCRIPT_CATALOG")
    if not catalogue:
        parser.error("set KSCRIPT_CATALOG to the catalogue of this build")
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary).resolve()
        for name in ("release", "projects", "home"):
            (work / name).mkdir()
        if args.old:
            old = args.old.resolve()
            version = subprocess.check_output([str(old), "--version"], text=True).split()[-1]
        else:
            old, version = released(work / "release")
        failed = 0
        for name, flags in STARTERS.items():
            maker = Project(old, work / "projects", work / "home", None)
            code, reply = maker.run("make", "app", name, *flags)
            if code:
                if name in MAY_BE_MISSING:
                    print(f"{name}: v{version} makes no such starter")
                    continue
                raise ValueError(f"v{version} cannot make the {name} starter: {json.dumps(reply)}")
            project = Project(args.new.resolve(), work / "projects" / name, work / "home",
                              Path(catalogue).resolve())
            try:
                print(f"{name} of v{version}: {upgrade(project, (version, name) in NEEDS_CODE)}")
            except ValueError as error:
                failed += 1
                print(f"FAIL {name} of v{version}: {error}")
        return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
