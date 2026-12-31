"""End to end with the real published libraries: install, download, vendor, update, uninstall.

    python3 -B tools/release_run.py --dist DIST --services FILE
    python3 -B tools/release_run.py --published

FILE is the kscript-services of the pinned catalogue, which the installer of a
release downloads and hands to the setup. DIST holds the developer setup that tools/dist.py made from a kscript built
with the publisher's key. Nothing stands in for GitHub: the libraries, their
signed lists and the services are the published ones. Each step prints what it
checked, and the first thing that does not hold ends the run.

With --installer-is-newest, for an installer that already carries the newest
catalogue, `kscript update` has nothing to move from and step C is left out.

With --published nothing is built: install.sh, or install.ps1 on Windows, of
this checkout installs the release that it names, as a person would, and steps
A, B and H run with that kscript.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import catalogue  # noqa: E402
import dist  # noqa: E402

WINDOWS = os.name == "nt"
# Two libraries that need no other, so a line of each is the whole selection.
LIBRARIES = ("kscript/html", "kscript/json")
PROGRAM = 'import "kscript/html" as _html\nimport "kscript/json" as _json\necho "ran"\n'


def checked(what):
    print(f"checked: {what}", flush=True)


def hold(condition, what, detail=""):
    if not condition:
        raise SystemExit(f"FAILED: {what}\n{detail}")
    checked(what)


class Computer:
    """An installation in its own folders, as on a computer that had none."""

    def __init__(self, work, name, install):
        self.home = work / name
        self.root = self.home / "kscript"
        self.bin = self.root / "bin"
        self.home.mkdir()
        self.env = {key: value for key, value in os.environ.items() if not key.startswith(("KSCRIPT_", "XDG_"))}
        self.env.update(HOME=str(self.home), USERPROFILE=str(self.home))
        install(self)
        self.cli = self.bin / dist.CLI

    def run(self, program, *arguments, cwd=None, ok=True):
        command = [str(program), *map(str, arguments)]
        print("$ " + " ".join([Path(command[0]).name, *command[1:]]), flush=True)
        done = subprocess.run(command, cwd=cwd or self.home, env=self.env, capture_output=True,
                              text=True, encoding="utf-8", errors="replace", timeout=900)
        if ok and done.returncode != 0:
            raise SystemExit(f"FAILED: exit {done.returncode}\n{done.stdout[-4000:]}\n{done.stderr[-4000:]}")
        return done

    def kscript(self, *arguments, **options):
        return self.run(self.cli, *arguments, **options)

    def result(self, *arguments, **options):
        return json.loads(self.kscript(*arguments, **options).stdout)["result"]

    def lists(self):
        """The releases that this installation has fetched, by number."""
        folder = self.root / "registry"
        return sorted(entry.name for entry in folder.iterdir() if entry.name[0].isdigit()) if folder.is_dir() else []


def from_build(setup, services):
    """The installer that dist.py made, handed the services as a release does."""
    def install(computer):
        computer.env["KSCRIPT_SETUP_SERVICES"] = str(services)
        computer.run(setup, "--root", computer.root)
        del computer.env["KSCRIPT_SETUP_SERVICES"]
    return install


def script(root):
    """The command that installs this checkout's release with the script that the
    install page names. A script gives a release candidate only when asked, with
    the catalogue that the candidate was tested with."""
    candidate = "-" in dist.VERSION
    if WINDOWS:
        return [shutil.which("powershell"), "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                "-File", str(ROOT / "install.ps1"), "-Root", str(root), "-NoModifyPath",
                *(["-Rc"] if candidate else [])]
    return ["/bin/sh", str(ROOT / "install.sh"), "--root", str(root), "--no-modify-path",
            *(["--rc"] if candidate else [])]


def published(computer):
    """The script that the install page names, into a folder of its own."""
    computer.run(*script(computer.root))


def manifest(project):
    return json.loads((project / "kscript.json").read_text(encoding="utf-8"))


def lines(project):
    return {name: line for name, line in manifest(project)["dependencies"].items() if name in LIBRARIES}


def contents(project):
    """kscript.json and every lock, as values, so that layout does not count."""
    names = ["kscript.json", "kscript.lock", "kscript.libs.lock"]
    return {name: json.loads((project / name).read_text(encoding="utf-8")) for name in names if (project / name).exists()}


def digests(folder):
    return {path.relative_to(folder).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(folder.rglob("*")) if path.is_file()}


def new_project(computer, name):
    project = computer.home / name
    project.mkdir()
    (project / "main.kscript").write_text(PROGRAM, encoding="utf-8", newline="\n")
    for library in LIBRARIES:
        computer.kscript("lib", "add", library, cwd=project)
    return project


def ran(computer, project):
    done = computer.kscript("run", "main.kscript", cwd=project)
    hold(json.loads(done.stdout)["result"]["output"] == "ran",
         f"{project.name}: the program runs and prints its line", done.stdout)


def git(computer, *arguments, cwd):
    computer.run(shutil.which("git"), *arguments, cwd=cwd)


def clean_computer(first, work, install):
    print("\n== A: a new project without libraries in git, then a clean computer", flush=True)
    project = new_project(first, "app")
    # An earlier release writes the folders, a later one the lines alone.
    if any("path" in line for line in lines(project).values()):
        reply = first.result("lib", "vendor", "--undo", cwd=project)
        hold(sorted(reply["downloaded"]) == sorted(LIBRARIES),
             "lib vendor --undo takes both libraries out: the publisher has exactly their files")
    hold(all("path" not in line and "digest" in line["pin"] for line in lines(project).values())
         and not digests(project / "libraries"), "kscript.json pins them without a path, and libraries/ holds no file")
    shutil.rmtree(first.root / "store")
    shutil.rmtree(project / ".kscript", ignore_errors=True)
    done = first.kscript("lib", "get", cwd=project)
    hold("downloading" in done.stderr, "lib get downloads them again into an empty store", done.stderr)
    ran(first, project)

    git(first, "init", "-q", cwd=project)
    git(first, "config", "user.name", "run", cwd=project)
    git(first, "config", "user.email", "run@example.invalid", cwd=project)
    git(first, "add", "-A", cwd=project)
    git(first, "commit", "-qm", "project", cwd=project)
    tracked = first.run(shutil.which("git"), "ls-files", cwd=project).stdout.split()
    hold(not any(path.startswith((".kscript/", "libraries/")) for path in tracked),
         "git holds no library", "\n".join(tracked))

    second = Computer(work, "clean", install)
    clone = second.home / "clone"
    options = ["-c", "core.autocrlf=true"] if WINDOWS else []
    git(second, *options, "clone", "-q", project, clone, cwd=second.home)
    before = contents(clone)
    # A setup fills the store, and this computer is to have nothing to build from.
    shutil.rmtree(second.root / "store", ignore_errors=True)
    if WINDOWS:
        hold(b"\r\n" in (clone / "kscript.json").read_bytes(), "the clone has kscript.json with CRLF line ends")
    done = second.kscript("lib", "get", "--locked", cwd=clone)
    hold("downloading" in done.stderr, "a clean computer downloads them with lib get --locked", done.stderr)
    ran(second, clone)
    hold(contents(clone) == before, "kscript.json and the locks have the same content afterwards")


def paths(computer):
    print("\n== B: a project with paths, and lib vendor there and back", flush=True)
    project = new_project(computer, "paths")
    computer.kscript("lib", "vendor", cwd=project)
    ran(computer, project)
    before = contents(project)
    files = digests(project / "libraries")
    ran(computer, project)
    hold(contents(project) == before and digests(project / "libraries") == files,
         "a run changes neither its files nor its libraries")
    computer.kscript("lib", "vendor", "--undo", cwd=project)
    ran(computer, project)
    computer.kscript("lib", "vendor", cwd=project)
    hold(contents(project) == before, "kscript.json and the locks have the same content after --undo and vendor")
    hold(digests(project / "libraries") == files, "libraries/ has the same bytes")
    ran(computer, project)
    return project


def number(release):
    return tuple(map(int, release.removeprefix("catalog/").split(".")))


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def with_service(computer, project):
    reply = computer.result("test", "--service", "local", cwd=project)
    hold(reply["passed"] > 0 and reply["failed"] == 0,
         f"{project.name}: its {reply['passed']} tests pass with the local service", json.dumps(reply)[:2000])


def started(computer, project):
    """Which service program a start with the local service runs. It is kept in the
    project for that, unlike the one of `kscript test`."""
    computer.kscript("db", "migrate", "--service", "local", cwd=project)
    return sha256(project / ".kscript/services" / dist.SERVICES)


def update(computer, project):
    print("\n== C: kscript update from the catalogue of the installer", flush=True)
    computer.kscript("make", "app", "shop", "--api")
    shop = computer.home / "shop"
    with_service(computer, shop)
    beside = sha256(computer.bin / dist.SERVICES)
    hold(started(computer, shop) == beside, "before the update a start runs the service beside kscript")

    installed = json.loads((computer.bin / dist.INDEX.name).read_bytes())["tag"]
    binaries = digests(computer.bin)
    versions = {name: line["pin"]["version"] for name, line in lines(project).items()}
    done = computer.kscript("update")
    print(done.stdout + done.stderr, flush=True)
    newest = max(computer.lists(), key=lambda name: number("catalog/" + name), default=None)
    hold(newest is not None and number("catalog/" + newest) > number(installed),
         f"the lists moved from {installed} to catalog/{newest}",
         "No newer catalogue is published than the one that this installer pins.")
    release = computer.root / "registry" / newest
    program = release / catalogue.services_asset()
    listed = json.loads((release / dist.INDEX.name).read_bytes())["sha256"][program.name]
    hold(program.is_file() and sha256(program) == listed, "the service program of that release is fetched and is what its index names")
    hold(digests(computer.bin) == binaries, "bin/ is unchanged")

    packages = json.loads((release / "kscript-packages-v1.json").read_bytes())["packages"]
    newer = sorted(name for name, version in versions.items() if set(packages[name]) - {version})
    reply = computer.result("lib", "update", cwd=project)
    print(json.dumps(reply), flush=True)
    moved = sorted(name for name, line in lines(project).items() if line["pin"]["version"] != versions[name])
    hold(reply["compiles"] is not False and moved == newer,
         f"lib update moves the libraries that have a newer version: {', '.join(newer) or 'none today'}")
    if not newer:
        print("not checked: that lib update moves a library, because none of these has a newer version", flush=True)
    ran(computer, project)

    with_service(computer, shop)
    hold(listed != beside and started(computer, shop) == listed,
         "after the update a start runs a private copy of the fetched service program")


def uninstall(computer):
    print("\n== H: uninstall", flush=True)
    foreign = [computer.root / "notes.txt", computer.bin / "notes.txt"]
    for path in foreign:
        path.write_text("mine", encoding="utf-8")
    store = digests(computer.root / "store")
    hold(bool(store), "the store holds libraries before")
    if WINDOWS:
        computer.run(shutil.which("powershell"), "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
                     ROOT / "uninstall.ps1", "-Root", computer.root)
    else:
        computer.run("/bin/sh", ROOT / "uninstall.sh", "--root", computer.root)
    hold(not computer.cli.exists() and not (computer.bin / dist.CATALOG.name).exists(), "kscript and its catalogue are gone")
    hold(not digests(computer.root / "registry"), "the fetched lists and programs are gone")
    hold(all(path.read_text(encoding="utf-8") == "mine" for path in foreign), "files of the person stay")
    hold(digests(computer.root / "store") == store, "the library store stays as it was")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dist", type=Path)
    parser.add_argument("--services", type=Path)
    parser.add_argument("--installer-is-newest", action="store_true")
    parser.add_argument("--published", action="store_true")
    arguments = parser.parse_args()
    if arguments.published:
        install, installer = published, "the published release installs with its script into an empty folder"
    elif arguments.dist and arguments.services:
        name = dist.archive_name(False).replace("kscript-", "kscript-setup-").removesuffix(".zip") + dist.EXE
        install = from_build(arguments.dist.resolve() / name, arguments.services.resolve())
        installer = "the installer of this build installs into an empty folder"
    else:
        parser.error("Give --dist and --services, or --published")
    # Git leaves read-only files, which Windows does not delete.
    with tempfile.TemporaryDirectory(prefix="kscript run ", ignore_cleanup_errors=True) as temporary:
        work = Path(temporary).resolve()
        first = Computer(work, "first", install)
        hold(first.cli.is_file(), installer)
        print(first.kscript("--version").stdout.strip(), flush=True)
        hold(first.kscript("--verify-libraries").stdout.strip() != "", "kscript accepts the signed catalogue it came with")
        clean_computer(first, work, install)
        project = paths(first)
        if arguments.published or arguments.installer_is_newest:
            print("\n== C: left out\nnot checked: kscript update, because this installer carries the newest catalogue",
                  flush=True)
        else:
            update(first, project)
        uninstall(first)
    print("\nEvery step held.", flush=True)


if __name__ == "__main__":
    main()
