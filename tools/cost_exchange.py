"""Identity of the clean Linux compiler used for native cost comparisons."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile

RECIPE = "cargo build --locked --release --features host,mcp,fmt,lsp,debug,ide,fast-build --bins"
TARGET = "x86_64-unknown-linux-musl"
NAMES = ("kscript", "kscript-css", "kscript-fmt")


def output(*args):
    return subprocess.check_output(args).strip()


def identity(sha):
    if not re.fullmatch("[a-f0-9]{40}", sha):
        raise ValueError("Expected a full compiler revision")
    if (os.environ.get("KSCRIPT_FAST_TARGET") != TARGET or os.environ.get("RUNNER_OS") != "Linux"
            or os.environ.get("RUNNER_ARCH") != "X64" or not os.environ.get("ImageVersion")
            or os.environ.get("ImageOS") != "ubuntu24"):
        raise ValueError("Unknown cost build platform")
    env = {k: v for k, v in os.environ.items() if k.startswith((
        "RUSTFLAGS", "RUSTC", "CARGO_PROFILE_", "CARGO_TARGET_", "CARGO_BUILD_", "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_INCREMENTAL", "SDKROOT", "CC", "CXX", "CFLAGS", "LDFLAGS", "KSCRIPT_FAST_TARGET",
        "KSCRIPT_CATALOGUE_PUBLIC_KEY"))}
    # Cargo's release default is non-incremental.
    env.setdefault("CARGO_INCREMENTAL", "0")
    parts = [sha, RECIPE, NAMES, env, os.environ["ImageOS"], os.environ["ImageVersion"],
             output("rustc", "-vV").decode(), output("cargo", "-Vv").decode()]
    return "cost-v1-" + hashlib.sha256(json.dumps(parts, sort_keys=True).encode()).hexdigest()


def package(folder, archive):
    paths = [folder / name for name in NAMES]
    if not all(p.is_file() and not p.is_symlink() and p.stat().st_size and os.access(p, os.X_OK) for p in paths):
        raise ValueError("Missing cost compiler executable")
    with tarfile.open(archive, "x:") as tar:
        for path in paths:
            tar.add(path, arcname=path.name, recursive=False)


if __name__ == "__main__":
    sha = output("git", "rev-parse", "HEAD").decode()
    if output("git", "status", "--porcelain", "--untracked-files=no"):
        raise SystemExit("Dirty compiler checkout")
    key = identity(sha)
    if sys.argv[1:] == ["save"] and sha == os.environ["GITHUB_SHA"]:
        package(Path("target/release"), Path("cost-exchange.tar"))
    elif sys.argv[1:] != ["key"]:
        raise SystemExit("Expected key or save at the selected revision")
    print(f"key={key}")
    print(f"sha={sha}")
