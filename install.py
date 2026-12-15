#!/usr/bin/env python3
"""Build and install kscript-lang alongside the original kscript."""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile

REPOSITORY = "https://github.com/orimovo/kscript-lang.git"
TOOLCHAIN = "1.91.1"
EXE = ".exe" if os.name == "nt" else ""
CLI = "kscript-lang" + EXE
FORMATTER = "kscript-fmt" + EXE
MARKER = ".kscript-lang-install"


def checkout(directory, revision):
    """Fetch one commit into a fresh repository, even when run inside another checkout."""
    env = {k: v for k, v in os.environ.items() if k not in {
        "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    }}

    def git(*args):
        return subprocess.check_output(
            ["git", "-c", "core.hooksPath=.git/disabled-hooks", *args],
            cwd=directory, env=env, text=True,
        ).strip()

    git("init", "--quiet")
    git("-c", "fetch.fsckObjects=true", "fetch", "--quiet", "--no-tags", "--depth=1",
        "--no-recurse-submodules", REPOSITORY, revision.lower() if revision else "refs/heads/main")
    commit = git("rev-parse", "--verify", "FETCH_HEAD^{commit}")
    if revision and commit != revision.lower():
        raise ValueError("Fetched commit differs from the requested revision")
    git("checkout", "--quiet", "--detach", "--no-recurse-submodules", commit)
    print(f"Building {REPOSITORY} at {commit}", flush=True)


def build(source, stage, production):
    outputs = {"kscript": CLI}
    args = ["rustup", "run", TOOLCHAIN, "cargo", "build", "--locked", "--release",
            "--no-default-features", "--message-format=json-render-diagnostics"]
    if not production:
        args.extend(["--features", "fmt,mcp"])
        outputs["kscript-fmt"] = FORMATTER
    for name in outputs:
        args.extend(["--bin", name])
    # Cargo reports the exact artifacts, including when CARGO_TARGET_DIR is set.
    messages = subprocess.check_output(args, cwd=source)
    for line in messages.splitlines():
        event = json.loads(line)
        if event["reason"] != "compiler-artifact" or not event["executable"]:
            continue
        name = outputs[event["target"]["name"]]
        shutil.copyfile(event["executable"], stage / name)
        (stage / name).chmod(0o755)
    for name in outputs.values():
        if not (stage / name).is_file():
            raise ValueError(f"Cargo did not produce {name}")
    context = subprocess.check_output([stage / CLI, "context"], cwd=stage,
                                      env=dict(os.environ, KSCRIPT_ENV="prod"))
    info = json.loads(context)["result"]
    tools = info["toolLibraries"]
    if (tools["kscript/mcp"]["linked"] != (not production)
            or tools["kscript/fmt"]["dispatch"] != (not production)):
        raise ValueError("Unexpected developer tools in the selected build")
    (stage / MARKER).write_text(info["version"] + "\n", encoding="utf-8")
    return info["version"]


def check_destination(root):
    legacy = [Path.home() / ".kscript"]
    if os.environ.get("LOCALAPPDATA"):
        legacy.append(Path(os.environ["LOCALAPPDATA"]) / "Programs" / "kscript")
    if os.environ.get("KSCRIPT_INSTALL"):
        legacy.append(Path(os.environ["KSCRIPT_INSTALL"]).expanduser())
    if any(root.is_relative_to(path.resolve()) for path in legacy):
        raise ValueError("Choose a separate --root outside the original KScript installation")
    bin_dir = root / "bin"
    if bin_dir.is_symlink() or bin_dir.resolve() != bin_dir:
        raise ValueError(f"Refusing linked bin directory {bin_dir}")
    if bin_dir.exists() and any(bin_dir.iterdir()):
        if not (bin_dir / MARKER).is_file() or any(
            p.name not in {CLI, FORMATTER, MARKER} or p.is_symlink() or not p.is_file()
            for p in bin_dir.iterdir()
        ):
            raise ValueError(f"Refusing to replace unmanaged files in {bin_dir}")
    return bin_dir


def install(source, root, production):
    if not all((source / name).is_file() for name in ("Cargo.toml", "Cargo.lock")):
        raise ValueError(f"Expected Cargo.toml and Cargo.lock in {source}")
    bin_dir = check_destination(root)
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root) as work:
        stage = Path(work) / "bin"
        stage.mkdir()
        version = build(source, stage, production)
        # Keep the existing install live until the complete replacement has run.
        check_destination(root)
        previous = Path(work) / "previous"
        if bin_dir.exists():
            bin_dir.rename(previous)
        try:
            stage.rename(bin_dir)
        except OSError:
            if previous.exists():
                previous.rename(bin_dir)
            raise
    print(f"Installed kscript-lang {version} in {bin_dir}")
    print("Run this command to add it to PATH in the current shell.")
    if os.name == "nt":
        quoted = str(bin_dir).replace("'", "''")
        print(f"$env:Path = '{quoted};' + $env:Path")
    else:
        print(f'export PATH={shlex.quote(str(bin_dir))}:"$PATH"')


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--root", type=Path, default=Path.home() / ".kscript-lang",
                        help="Installation directory (default: ~/.kscript-lang)")
    parser.add_argument("--production", action="store_true", help="Omit formatter and MCP")
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--source", type=Path, help="Build a trusted local checkout")
    source.add_argument("--revision", help="Fetch a specific full 40-hex Git commit")
    args = parser.parse_args()
    if args.revision is not None and not re.fullmatch("[0-9a-fA-F]{40}", args.revision):
        parser.error("--revision requires a full 40-hex Git commit")
    root = args.root.expanduser().resolve()
    if args.source or (not args.revision and globals().get("__file__", "<stdin>") != "<stdin>"):
        directory = args.source or Path(__file__).resolve().parent
        install(directory.expanduser().resolve(), root, args.production)
    else:
        with tempfile.TemporaryDirectory() as directory:
            checkout(directory, args.revision)
            install(Path(directory), root, args.production)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        sys.exit(f"kscript-lang install failed: {error}")
