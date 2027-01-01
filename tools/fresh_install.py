#!/usr/bin/env python3
"""A fresh developer install, and then no network.

    python3 -B tools/fresh_install.py --dist DIST --services FILE

install.sh, or install.ps1 on Windows, of this checkout runs as it is, with the
real curl, asking for the release candidate if this checkout is one. tests/support/releases.py stands in for GitHub and serves the setup
in DIST that tools/dist.py made from this checkout, and the pinned catalogue in
target/ (tools/catalogue.py fetch --services). Then every proxy points at a
closed port, and a project whose lines have no path checks and runs from the
store that the install filled. Last, with the stand-in releases again, a project
with environments starts from an empty store under each command that reads them.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import catalogue  # noqa: E402
import cut_release  # noqa: E402
import dist  # noqa: E402
from release_run import LIBRARIES, PROGRAM, Computer, checked, hold, ran, script  # noqa: E402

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


def nothing_held(computer, project):
    """Away with the lists, the store and the project's own copies, as on a
    computer or in an image that has only the program and the sources."""
    for folder in (computer.root / "registry", computer.root / "store", project / ".kscript" / "libraries"):
        if folder.exists():
            shutil.rmtree(folder)


def downloading(computer, files, project, *arguments, **named):
    """Runs one command where GitHub is a stand-in: how it ended, and what it asked for."""
    env = {key: value for key, value in computer.env.items() if not key.lower().endswith("_proxy")}
    plan = {"command": [str(computer.cli), *arguments], "folder": str(files), "cwd": str(project),
            "redirect": False, "downgrade": False, "env": named, "timeout": 300}
    print("$ kscript " + " ".join(arguments), flush=True)
    done = subprocess.run([sys.executable, "-B", str(ROOT / "tests/support/releases.py"), json.dumps(plan)],
                          env=env, check=True, capture_output=True, text=True, timeout=360)
    return json.loads(done.stdout)


def addressed(computer, project):
    """A new application with accounts is not built or deployed for production
    without its address, and the commands that the refusal names end well."""
    build = ["build", "main.kscript", "--out", str(computer.home / f"unaddressed{dist.EXE}"), "--locked"]
    refused = computer.kscript(*build, cwd=project, ok=False)
    hold(refused.returncode != 0 and "KS_ORIGIN" in refused.stdout, "a production build asks for http.origin",
         refused.stdout[-4000:])
    plan = computer.result("deploy", "--env", "server", "--plan", cwd=project)
    hold([blocker["code"] for blocker in plan.get("blockers", [])] == ["KS_ORIGIN"],
         "a deployment plan names it as a blocker", json.dumps(plan)[:4000])
    locked = computer.kscript("deploy", "--lock", cwd=project, ok=False)
    hold(locked.returncode != 0 and "KS_ORIGIN" in locked.stdout, "deploy --lock stops too", locked.stdout[-4000:])
    main = project / "main.kscript"
    source = main.read_bytes()
    main.write_bytes(source + b"\nfn (\n")
    plan = computer.result("deploy", "--env", "server", "--plan", cwd=project)
    main.write_bytes(source)
    hold("blockers" not in plan and "was not checked for server" in " ".join(plan.get("notes", [])),
         "a program that cannot be read is said to be unchecked", json.dumps(plan)[:4000])
    # One of the two environments gets its own address: it is not held back by the other.
    manifest = json.loads((project / "kscript.json").read_text(encoding="utf-8"))
    manifest.setdefault("environments", {}).setdefault("production", {})["origin"] = "https://shop.example"
    (project / "kscript.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8", newline="\n")
    for words in (["lib", "get"], ["lock"]):
        computer.kscript(*words, cwd=project)
    locked = computer.kscript("deploy", "--lock", cwd=project)
    hold("the environment server has no address" in locked.stderr,
         "deploy --lock goes on, and names the environment that has no address", locked.stderr[-4000:])
    plan = computer.result("deploy", "--env", "production", "--plan", cwd=project)
    hold("blockers" not in plan, "the environment with its own address has no blocker", json.dumps(plan)[:4000])
    plan = computer.result("deploy", "--env", "server", "--plan", cwd=project)
    hold([blocker.get("environment") for blocker in plan.get("blockers", [])] == ["server"],
         "the other one is named as blocked", json.dumps(plan)[:4000])
    manifest.setdefault("http", {})["origin"] = "https://shop.example"
    (project / "kscript.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8", newline="\n")
    for words in (["lib", "get"], ["lock"], ["deploy", "--lock"]):
        computer.kscript(*words, cwd=project)
    computer.kscript(*build, cwd=project)


def environments(computer, files):
    """Every command that reads the environments of a project downloads what the
    computer lacks. Reading them loads libraries, before anything else does."""
    with zipfile.ZipFile(files / "libraries" / catalogue.BUNDLE) as bundle:
        bundle.extractall(files / "libraries")
    made = computer.result("make", "app", "server", "--fullstack", "--docker", "--deploy", "server",
                           "--database", "sqlite")
    hold(any("cannot be tried in the local container" in note for note in made["notes"]),
         "make app --docker says where sign-in can be tried", json.dumps(made["notes"])[:4000])
    project = computer.home / "server"
    (project / "hello.kscript").write_text("echo 1\n", encoding="utf-8", newline="\n")
    addressed(computer, project)
    computer.kscript("make", "schedule", cwd=project)
    computer.kscript("lib", "add", "kscript/schedule", cwd=project)
    out = iter(range(100))
    commands = [
        ["env"],
        ["run", "--list"],
        ["run", "hello.kscript"],
        ["hello.kscript"],
        ["serve", "hello.kscript"],
        ["build", "main.kscript", "--out", None, "--locked"],
        ["build", "main.kscript", "--out", None, "--env", "prod", "--locked"],
        ["check", "main.kscript", "--locked"],
        ["test", "--service", "local"],
        ["deploy", "--env", "server", "--plan"],
        ["deploy", "--lock"],
        ["schedule", "list"],
        ["worker", "--once"],
    ]
    for words in commands:
        words = [str(computer.home / f"built-{next(out)}{dist.EXE}") if word is None else word for word in words]
        nothing_held(computer, project)
        seen = downloading(computer, files, project, *words)
        said = seen["output"][-3000:]
        hold("package.kspkg" in seen["https"] and "KS_LIBRARY_MISSING" not in said
             and "KS_CATALOG" not in said and seen["http"] == [],
             f"with nothing held, kscript {' '.join(words[:2])} downloads its libraries", json.dumps(seen)[-4000:])
    nothing_held(computer, project)
    seen = downloading(computer, files, project, "env", "--offline")
    hold(seen["https"] == [] and seen["code"] != 0, "--offline asks for nothing", json.dumps(seen)[-4000:])
    computer.env["KSCRIPT_NO_DOWNLOADS"] = "1"
    seen = downloading(computer, files, project, "env")
    del computer.env["KSCRIPT_NO_DOWNLOADS"]
    hold(seen["https"] == [] and seen["code"] != 0, "KSCRIPT_NO_DOWNLOADS asks for nothing", json.dumps(seen)[-4000:])
    # A certificate file of the person counts, on every system.
    other, key = computer.home / "other.pem", computer.home / "other.key"
    request = computer.home / "other.request"
    request.write_text("[req]\ndistinguished_name=name\nprompt=no\n[name]\nCN=other\n", encoding="utf-8")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
                    "-config", request, "-keyout", key, "-out", other], check=True, capture_output=True)
    nothing_held(computer, project)
    seen = downloading(computer, files, project, "env", CURL_CA_BUNDLE=str(other))
    hold(seen["https"] == [] and seen["code"] != 0 and "certificate is not trusted" in seen["output"],
         "a certificate file that does not vouch for the server refuses it", json.dumps(seen)[-4000:])
    seen = downloading(computer, files, project, "env", CURL_CA_BUNDLE=str(computer.home / "none.pem"))
    hold(seen["https"] == [] and seen["code"] != 0 and "CURL_CA_BUNDLE names a file" in seen["output"],
         "a certificate file that is not there is named", json.dumps(seen)[-4000:])
    plain = computer.home / "plain"
    plain.mkdir()
    (plain / "main.kscript").write_text("echo 1\n", encoding="utf-8", newline="\n")
    seen = downloading(computer, files, plain, "main.kscript")
    hold(seen["https"] == [] and seen["output"].strip() == "1", "a program without a library stays silent",
         json.dumps(seen)[-4000:])


def install_script(name, folder, release=False):
    """The install script of this checkout. catalogue.json may name a newer
    catalogue than the script pins, as between two releases: the next cut writes
    it into the script, so a copy with those pins is run. A release commit has
    been cut, so its scripts run as they are."""
    if release:
        return ROOT / name
    pin = catalogue.load_pin()
    files = {each: (ROOT / each).read_bytes().decode("utf-8") for each in ("install.sh", "install.ps1")}
    before = cut_release.catalogue_pins(files, "-" not in dist.VERSION, pin["tag"], pin["sha256"])
    if before[name] == pin["tag"]:
        return ROOT / name
    copy = folder / name
    copy.write_bytes(files[name].encode("utf-8"))
    print(f"{name} pins {before[name]} and catalogue.json names {pin['tag']}: "
          "running a copy with the pins that the next release gets", flush=True)
    return copy


def installed(files, release=False):
    """What Computer calls: the script that the install page names."""
    def install(computer):
        command = [str(install_script(Path(part).name, computer.home, release))
                   if part.endswith(("install.sh", "install.ps1")) else part for part in script(computer.root)]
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
    parser.add_argument("--release", action="store_true", help="the checkout is a release: correct no pin")
    arguments = parser.parse_args()
    name = dist.archive_name(False).replace("kscript-", "kscript-setup-").removesuffix(".zip") + dist.EXE
    # Git and scanners leave files that Windows does not delete at once.
    with tempfile.TemporaryDirectory(prefix="kscript fresh ", ignore_cleanup_errors=True) as temporary:
        work = Path(temporary).resolve()
        files = work / "releases"
        served(files, arguments.dist.resolve() / name, arguments.services.resolve())
        computer = Computer(work, "fresh", installed(files, arguments.release))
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
        environments(computer, files)
    print("\nEvery step held.", flush=True)


if __name__ == "__main__":
    main()
