#!/usr/bin/env python3
"""A fresh developer install, and then no network.

    python3 -B tools/fresh_install.py --dist DIST --services FILE

install.sh, or install.ps1 on Windows, of this checkout runs as it is, with the
real curl. tests/support/releases.py stands in for GitHub and serves the setup
in DIST that tools/dist.py made from this checkout, and the pinned catalogue in
target/ (tools/catalogue.py fetch --services). Then every proxy points at a
closed port, and a project whose lines have no path checks and runs from the
store that the install filled.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import catalogue  # noqa: E402
import dist  # noqa: E402
from release_run import LIBRARIES, PROGRAM, WINDOWS, Computer, checked, hold, ran  # noqa: E402

TARGET = ROOT / "target"
# Nothing listens here.
CUT = "http://127.0.0.1:9"


def served(folder, setup, services):
    """The files of both releases, in the folders that releases.py reads."""
    libraries = folder / "libraries"
    libraries.mkdir(parents=True)
    shutil.copy(setup, folder / setup.name)
    digest = hashlib.sha256(setup.read_bytes()).hexdigest()
    (folder / "SHA256SUMS").write_bytes(f"{digest}  {setup.name}\n".encode())
    tag = catalogue.load_pin()["tag"]
    (libraries / "SHA256SUMS").write_bytes(catalogue.download(tag, "SHA256SUMS"))
    names = [catalogue.CATALOG, catalogue.EDITOR, catalogue.INDEX, catalogue.SIGNATURE,
             catalogue.BUNDLE, *catalogue.LISTS]
    for name in names:
        hold((TARGET / name).is_file(), f"target/ has {name} of {tag}")
        shutil.copy(TARGET / name, libraries / name)
    shutil.copy(services, libraries / catalogue.services_asset())


def lines_of(project):
    return json.loads((project / "kscript.json").read_text(encoding="utf-8"))["dependencies"]


def installed(files):
    """What Computer calls: the script that the install page names."""
    def install(computer):
        if WINDOWS:
            command = [shutil.which("powershell"), "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                       "-File", str(ROOT / "install.ps1"), "-Root", str(computer.root), "-NoModifyPath"]
        else:
            command = ["/bin/sh", str(ROOT / "install.sh"), "--root", str(computer.root), "--no-modify-path"]
        env = {"HOME": str(computer.home), "USERPROFILE": str(computer.home)}
        plan = {"command": command, "folder": str(files), "downgrade": False, "env": env, "timeout": 600}
        done = subprocess.run([sys.executable, "-B", str(ROOT / "tests/support/releases.py"), json.dumps(plan)],
                              env=computer.env, check=True, capture_output=True, text=True, timeout=660)
        seen = json.loads(done.stdout)
        print(seen["output"], flush=True)
        hold(seen["code"] == 0, "the install script installs from the stand-in releases", json.dumps(seen)[:4000])
        hold(catalogue.BUNDLE in seen["https"], "it downloads the bundle of its catalogue")
        hold(seen["http"] == [], "nothing is asked for over plain HTTP")
    return install


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--services", type=Path, required=True)
    arguments = parser.parse_args()
    name = dist.archive_name(False).replace("kscript-", "kscript-setup-").removesuffix(".zip") + dist.EXE
    # Git and scanners leave files that Windows does not delete at once.
    with tempfile.TemporaryDirectory(prefix="kscript fresh ", ignore_cleanup_errors=True) as temporary:
        work = Path(temporary).resolve()
        files = work / "releases"
        served(files, arguments.dist.resolve() / name, arguments.services.resolve())
        computer = Computer(work, "fresh", installed(files))
        computer.env.update(https_proxy=CUT, HTTPS_PROXY=CUT, http_proxy=CUT, ALL_PROXY=CUT)
        computer.env.pop("NO_PROXY", None)
        computer.env.pop("no_proxy", None)
        checked("the network is cut from here on")

        packages = json.loads((TARGET / "kscript-packages-v1.json").read_bytes())["packages"]
        lines = {}
        for library in LIBRARIES:
            (version, entry), = packages[library].items()
            lines[library] = {"pin": {"version": version, "digest": entry["digest"], "size": entry["size"]}}
        project = computer.home / "stored"
        project.mkdir()
        text = json.dumps({"schemaVersion": 1, "dependencies": lines}, indent=2) + "\n"
        (project / "kscript.json").write_text(text, encoding="utf-8", newline="\n")
        (project / "main.kscript").write_text(PROGRAM, encoding="utf-8", newline="\n")
        computer.kscript("check", "main.kscript", cwd=project)
        ran(computer, project)
        hold(not (project / "libraries").exists(), "lines without a path need nothing in the project")
        added = computer.home / "added"
        added.mkdir()
        (added / "main.kscript").write_text(PROGRAM, encoding="utf-8", newline="\n")
        for library in LIBRARIES:
            computer.kscript("lib", "add", library, cwd=added)
        hold(all("path" not in line for line in lines_of(added).values()) and not (added / "libraries").exists(),
             "lib add takes both libraries from the store and writes no folder")
        ran(computer, added)
        computer.kscript("make", "app", "shop", "--api")
        shop = computer.home / "shop"
        stored = [line for name, line in lines_of(shop).items() if name.startswith("kscript/") and "pin" in line]
        hold(all("path" not in line for line in stored) and stored and not (shop / "libraries").exists(),
             "make app takes its libraries from the store and writes no folder")
        computer.kscript("check", "main.kscript", "--locked", cwd=shop)
    print("\nEvery step held.", flush=True)


if __name__ == "__main__":
    main()
