"""The starters of the last KScript release, moved to this build with `lib update`.

  starter_upgrade.py --new KSCRIPT [--old KSCRIPT] [--signed]
  starter_upgrade.py --number

The libraries of this build are those of KSCRIPT_CATALOG. Without --old the
development archive of the last release is downloaded from GitHub and checked
against its SHA256SUMS. Its starters are made with the libraries beside it.

With --signed, KSCRIPT was built with the publisher's key, so both it and the
released kscript read the signed list of rights, as two installations would,
and a project has to keep its rights. The release also gets its libraries in the
store, as its installer puts them there. A build without the key reads no list,
so then neither gets one.

The newest libraries may already need what this build has and the last release
lacks, and then say that they need a KScript after it. main has the number of
the last release until the next one is cut, so `--number` gives the checkout the
number after it, before KSCRIPT is built. A checkout with a number of its own,
as the next release has, keeps it.

Each starter is checked and tested with the released kscript first. After
`lib update`, what passed there must pass, and a test that failed there, such
as one that needs a service this computer lacks, may only fail in the same way.

One known break has its documented step applied here (FENCE_BREAK), and then
owes everything that any other starter owes.

A starter that needs hand changes is named in the change list of the coming
release, `progress/DATE-release-X-Y-Z.md`, under `# KScript X.Y.Z: changes since
LAST`, as `Starters to change by hand: web, api.` Its libraries must still move.
"""
import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
from zipfile import ZipFile

from catalogue import BUNDLE, INDEX, LIMITS, LISTS, RIGHTS, checksums

REPOSITORY = "https://github.com/orimovo/kscript-lang"
LIBRARIES = "https://github.com/orimovo/kscript-libraries"
CATALOG = "kscript-libraries-v1.json"
TAG = re.compile(r"refs/tags/v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
# And, of a signed release, each list that its index names.
BESIDE = ("kscript", CATALOG, "kscript-ide.vsix", INDEX, "kscript-registry-v1.sig")
STARTERS = {"web": ["--web"], "fullstack": ["--fullstack"], "api": ["--api"], "app": [],
            "issues": ["--issues"], "desktop": ["--desktop"]}
# A release may come before windows did.
MAY_BE_MISSING = {"desktop"}
HAND = re.compile(r"^Starters to change by hand: (.+?)\.?$", re.M)
ROOT = Path(__file__).resolve().parents[1]
# The tests that a library carries, where a starter keeps its copy.
LIBRARY = re.compile(r"(\./)?(libraries/|kscript-)")
# A break that is known, intended and stated in the release note: a block of
# these starters, made by these releases, holds lines left of its indented
# closing fence, which this build refuses. The documented step is to move that
# fence to the start of its line. Nothing else is allowed by this.
FENCE_BREAK = {"issues": (0, 24, 1)}
FENCE_ERROR = "This line is indented less than the closing fence of its block"
OPENING = re.compile(r"(?<!`)(`{3,})[^`]*$")


def last_release(refs):
    """The highest X.Y.Z among the lines of `git ls-remote --tags`."""
    found = [tuple(map(int, match.groups())) for line in refs.splitlines()
             if (match := TAG.search(line))]
    if not found:
        raise ValueError("No release tag")
    return ".".join(map(str, max(found)))


def tags():
    return subprocess.check_output(["git", "ls-remote", "--tags", REPOSITORY], text=True, timeout=60)


def number(root, last):
    """Give a checkout that still has the number of the last release the next one."""
    major, minor, patch = last.split(".")
    after = f"{major}.{minor}.{int(patch) + 1}"
    package = re.compile(rf'^(\[(?:\[package\]|package)\]\nname = "kscript"\n(?:[a-z-]+ = .*\n)*?version = ")'
                         rf'{re.escape(last)}"$', re.M)
    files = {path: (root / path).read_text(encoding="utf-8") for path in ("Cargo.toml", "Cargo.lock")}
    found = [len(package.findall(text)) for text in files.values()]
    if found == [0, 0]:
        return None
    if found != [1, 1]:
        raise ValueError(f"Cargo.toml and Cargo.lock must both name kscript {last} once")
    for path, text in files.items():
        (root / path).write_text(package.sub(rf'\g<1>{after}"', text), encoding="utf-8")
    return after


def archive_name(system, machine):
    system = {"Linux": "linux", "Darwin": "macos"}[system]
    machine = {"x86_64": "x64", "AMD64": "x64", "aarch64": "arm64", "arm64": "arm64"}[machine]
    return f"kscript-{system}-{machine}-dev.zip"


def hand_changes(root, version):
    """The starters of `version` that the coming change list says to change."""
    since = re.compile(rf"# KScript \S+: changes since {re.escape(version)}\n")
    found = set()
    for path in sorted(root.glob("progress/*-release-*.md")):
        text = path.read_text(encoding="utf-8")
        if since.match(text):
            found.update(name.strip() for line in HAND.findall(text) for name in line.split(","))
    if found - set(STARTERS):
        raise ValueError(f"No such starter in the change list: {sorted(found - set(STARTERS))}")
    return found


def outcomes(command, code, reply):
    """What a command and each of its tests came to: None, or the code of what is wrong."""
    result = reply.get("result") or {}
    problems = reply.get("diagnostics") or result.get("diagnostics") or []
    cases = result.get("cases") or []
    whole = problems[0]["code"] if problems else None
    if code and not whole and not any(not case["passed"] for case in cases):
        whole = f"exit {code}"
    found = {command: whole}
    for case in cases:
        failed = (case.get("diagnostic") or {}).get("code", "failed")
        found[f"{case['file']} {case['name']}"] = None if case["passed"] else failed
    return found


def worse(before, after):
    """What passed before and does not now, or fails in another way.

    A new version of a library may bring other tests of its own. One that
    fails may only fail as something did before.
    """
    known = {code for code in before.values() if code}
    found = []
    for key in before.keys() | after.keys():
        if key not in after:
            if not LIBRARY.match(key):
                found.append(key)
        elif after[key] not in (None, *([before[key]] if key in before else known)):
            found.append(key)
    return sorted(found)


def only_the_fence(name, version, reply):
    """Whether `lib update` refused this starter for the known break and for nothing else."""
    last = FENCE_BREAK.get(name)
    if not last or tuple(map(int, version.split("-")[0].split("."))) > last:
        return False
    # The reply names the refusal first, and then what caused it.
    problems = reply.get("diagnostics") or []
    if not problems or problems[0].get("code") != "KS_PACKAGE_CONFLICT":
        return False
    causes = problems[1:]
    return bool(causes) and all(cause.get("code") == "KS_SYNTAX" and cause.get("message") == FENCE_ERROR
                                and cause.get("file") and "span" in cause for cause in causes)


def move_fences(folder):
    """The documented step: each closing fence with lines of its block left of it
    goes to the start of its line. Gives the files that changed."""
    changed = []
    for path in sorted(folder.rglob("*.kscript")):
        if ".kscript" in path.relative_to(folder).parts[:-1] or path.is_symlink() or not path.is_file():
            continue
        lines = path.read_bytes().decode("utf-8").split("\n")
        at, moved = 0, False
        while at < len(lines):
            opened = OPENING.search(lines[at].rstrip("\r"))
            if not opened or lines[at].lstrip().startswith("//"):
                at += 1
                continue
            closing = re.compile(rf"[ \t]*`{{{len(opened[1])},}}")
            end = next((i for i in range(at + 1, len(lines)) if closing.match(lines[i])), None)
            if end is None:
                break
            indent = lines[end][:len(lines[end]) - len(lines[end].lstrip(" \t"))]
            if any(line.strip(" \t\r") and not line.startswith(indent) for line in lines[at + 1:end]):
                lines[end] = lines[end][len(indent):]
                moved = True
            at = end + 1
        if moved:
            path.write_bytes("\n".join(lines).encode("utf-8"))
            changed.append(path.relative_to(folder).as_posix())
    return changed


def fetch(url, limit):
    request = urllib.request.Request(url, headers={"User-Agent": "kscript-starter-upgrade"})
    with urllib.request.urlopen(request, timeout=120) as response:
        data = response.read(limit + 1)
    if not 0 < len(data) <= limit:
        raise ValueError(f"Missing or oversized {url}")
    return data


def released(folder, signed=False):
    """The `kscript` of the last release and its version."""
    version = last_release(tags())
    base = f"{REPOSITORY}/releases/download/v{version}"
    name = archive_name(platform.system(), platform.machine())
    sums = checksums(fetch(f"{base}/SHA256SUMS", 65536))
    data = fetch(f"{base}/{name}", 64 * 1024 * 1024)
    if sha256(data).hexdigest() != sums.get(name):
        raise ValueError(f"{name} of v{version} does not match SHA256SUMS")
    return unpack(data, folder, signed), version


def fill_store(kscript, home):
    """The last step of an installation: the libraries of the release go into the
    store. The released kscript checks the bundle against its signed index."""
    index = kscript.with_name(INDEX)
    # A release from before the store has no bundle.
    if not index.is_file() or BUNDLE not in json.loads(index.read_bytes()).get("sha256", {}):
        return False
    env = {key: value for key, value in os.environ.items() if not key.startswith("KSCRIPT_")}
    env.update(KSCRIPT_ENV="dev", KSCRIPT_HOME=str(home))

    def run(option, **more):
        done = subprocess.run([str(kscript), option], env=env, capture_output=True, timeout=120, **more)
        said = done.stdout.decode()
        if done.returncode:
            raise ValueError(f"kscript {option} ended with {done.returncode}: {said[-2000:]}")
        return said

    tag = run("--verify-libraries").split()[0]
    if not re.fullmatch(r"catalog/[0-9]+\.[0-9]+", tag):
        raise ValueError(f"The release names no catalogue: {tag!r}")
    url = f"{LIBRARIES}/releases/download/{tag.replace('/', '%2F')}/{BUNDLE}"
    said = run("--fill-store", input=fetch(url, LIMITS[BUNDLE]))
    if not re.match(r"Put [1-9][0-9]* libraries in the store\s*$", said):
        raise ValueError(f"The store of the release is not filled: {said!r}")
    return True


def named_lists(index):
    """The lists that a signed index names. A kscript with the publisher's key
    reads each of them beside itself."""
    named = json.loads(index).get("sha256", {})
    return tuple(name for name in LISTS if name in named)


def unpack(data, folder, signed=False):
    """The files that the released kscript reads beside itself, by name."""
    with ZipFile(BytesIO(data)) as archive:
        # A signed release has the signature of its catalogue there too.
        members = archive.namelist()
        present = [member for member in BESIDE if member in members]
        if signed:
            # What gives the first-party libraries their rights without a line.
            if RIGHTS not in members:
                raise ValueError(f"The release archive has no {RIGHTS}")
            lists = {RIGHTS, *(named_lists(archive.read(INDEX)) if INDEX in members else ())}
            if missing := sorted(lists - set(members)):
                raise ValueError(f"The release archive has no {', '.join(missing)}")
            present += sorted(lists)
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

    def outcomes(self):
        found = outcomes("check", *self.run("check", "--locked"))
        found.update(outcomes("test", *self.run("test")))
        return found


def install(new, catalogue, folder):
    """The new build with what an installation has beside it: the catalogue, its
    signed index and lists, and the editor extension."""
    shutil.copy2(new, folder / "kscript")

    def copy(name):
        source = catalogue.parent / (catalogue.name if name == CATALOG else name)
        if not source.is_file():
            raise ValueError(f"{source} is missing: an installation has it")
        shutil.copyfile(source, folder / name)

    for name in BESIDE[1:]:
        copy(name)
    for name in named_lists((folder / INDEX).read_bytes()):
        copy(name)
    return folder / "kscript"


def check_signatures(kscript):
    """Fails unless this kscript holds its catalogue to the publisher's signature."""
    env = {key: value for key, value in os.environ.items() if not key.startswith("KSCRIPT_")}
    done = subprocess.run([str(kscript), "--verify-libraries"], env={**env, "KSCRIPT_ENV": "dev"},
                          capture_output=True, text=True, timeout=120)
    if done.returncode or not done.stdout.startswith("catalog/"):
        raise ValueError("--signed needs a --new built with KSCRIPT_CATALOGUE_PUBLIC_KEY and a signed "
                         f"catalogue. --verify-libraries ended with {done.returncode} and said: "
                         f"{(done.stdout + done.stderr)[-2000:]!r}")


def listed_rights(project):
    """The rights that the signed list gives each library of the project, as
    `tree --why` says them."""
    manifest = json.loads((project.folder / "kscript.json").read_text(encoding="utf-8"))
    found = {}
    for name in manifest.get("dependencies", {}):
        rights = (project.run("tree", "main.kscript", "--why", name)[1].get("result") or {}).get("listedRights")
        if rights:
            found[name] = sorted(rights)
    return found


def lost_rights(before, after):
    """Each listed right of before that is not there any more."""
    return sorted(f"{name} {right}" for name, rights in before.items()
                  for right in rights if right not in after.get(name, []))


def upgrade(new, before, by_hand, name="", version=""):
    """What `lib update` owes a project of the last release."""
    code, reply = new.run("lib", "update")
    stepped = []
    if not by_hand and only_the_fence(name, version, reply):
        if not (stepped := move_fences(new.folder)):
            raise ValueError(f"The documented step finds nothing to change: {json.dumps(reply)[:3000]}")
        code, reply = new.run("lib", "update")
    says_yes = code == 0 and reply["result"]["compiles"] is True
    if not says_yes and not by_hand:
        raise ValueError(f"lib update: expected yes, got {json.dumps(reply)[:3000]}")
    done = new.result("lib", "update", "--anyway")
    stayed = [item for item in done["kept"] if item["reason"] != "current"]
    if stayed:
        raise ValueError(f"lib update left starter libraries behind: {stayed}")
    locked, _ = new.run("lock")
    broken = worse(before, new.outcomes()) if not locked else ["lock"]
    if by_hand:
        if says_yes and broken:
            raise ValueError(f"lib update said yes, and these fail: {broken}")
        return "libraries updated; the change list says its own code needs changes"
    if broken:
        raise ValueError(f"Worse than with the release: {broken} {new.outcomes()}")
    failing = sorted({code for code in before.values() if code})
    note = f" (with the release already: {', '.join(failing)})" if failing else ""
    step = f" after the documented step in {', '.join(stepped)}" if stepped else ""
    return f"updated{step}, checks and tests as with the release{note}"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    what = parser.add_mutually_exclusive_group(required=True)
    what.add_argument("--new", type=Path)
    what.add_argument("--number", action="store_true", help="number this checkout after the last release")
    parser.add_argument("--old", type=Path)
    parser.add_argument("--signed", action="store_true", help="compare the listed rights too")
    args = parser.parse_args(argv)
    if args.number:
        after = number(ROOT, last_release(tags()))
        print(f"This checkout is {after} now" if after else "This checkout has a number of its own")
        return 0
    catalogue = os.environ.get("KSCRIPT_CATALOG")
    if not catalogue:
        parser.error("set KSCRIPT_CATALOG to the catalogue of this build")
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary).resolve()
        for name in ("release", "projects", "home", "new"):
            (work / name).mkdir()
        new, beside = args.new.resolve(), Path(catalogue).resolve()
        if args.signed:
            # Read as an installation reads them, not from KSCRIPT_CATALOG.
            try:
                new, beside = install(new, beside, work / "new"), None
                check_signatures(new)
            except ValueError as error:
                parser.error(str(error))
        if args.old:
            old = args.old.resolve()
            version = subprocess.check_output([str(old), "--version"], text=True).split()[-1]
        else:
            old, version = released(work / "release", args.signed)
        if args.signed:
            fill_store(old, work / "home")
        by_hand = hand_changes(ROOT, version)
        failed = listed = 0
        for name, flags in STARTERS.items():
            maker = Project(old, work / "projects", work / "home", None)
            code, reply = maker.run("make", "app", name, *flags)
            if code:
                if name in MAY_BE_MISSING:
                    print(f"{name}: v{version} makes no such starter")
                    continue
                raise ValueError(f"v{version} cannot make the {name} starter: {json.dumps(reply)}")
            folder = work / "projects" / name
            project = Project(new, folder, work / "home", beside)
            try:
                # On a copy: a test may leave data behind.
                first = work / "before" / name
                shutil.copytree(folder, first, symlinks=True)
                was = Project(old, first, work / "home", None)
                before = was.outcomes()
                held = listed_rights(was) if args.signed else {}
                listed += bool(held)
                # A released starter that does not check proves nothing.
                if before["check"] and name not in by_hand:
                    raise ValueError(f"v{version} does not check its own starter: {before['check']}")
                said = upgrade(project, before, name in by_hand, name, version)
                if held:
                    if lost := lost_rights(held, listed_rights(project)):
                        raise ValueError(f"the update lost listed rights: {', '.join(lost)}")
                    said += f". Kept: {', '.join(f'{lib} {r}' for lib, rs in sorted(held.items()) for r in rs)}"
                print(f"{name} of v{version}: {said}")
            except ValueError as error:
                failed += 1
                print(f"FAIL {name} of v{version}: {error}")
        if args.signed:
            if not listed:
                print(f"FAIL: no starter of v{version} has a listed right, so none was compared")
                return 1
            print(f"Starters whose listed rights were compared: {listed}")
        return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
