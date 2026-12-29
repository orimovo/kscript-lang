"""Bind Preflight to the suite, toolchain, absolute paths and build settings."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys


def key(suite, env, output=subprocess.check_output):
    # Scurry separately checks the source tree (including the workflow, feature
    # list, lockfile, catalogue pin and nextest digest) and runner image.
    settings = {name: value for name, value in env.items() if name.startswith((
        "CARGO_PROFILE_", "CARGO_TARGET_", "CARGO_BUILD_", "CARGO_ENCODED_RUSTFLAGS",
        "RUSTFLAGS", "RUSTC", "KSCRIPT_FAST_TARGET", "KSCRIPT_TEST_NO_OPT",
        "KSCRIPT_CATALOG", "CC", "CFLAGS", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"))}
    if suite not in ("default", "host", "parallel"):
        raise ValueError("Unknown archive suite")
    inputs = [suite, str(Path.cwd()), settings]
    for command in (["rustc", "-vV"], ["cargo", "-vV"], ["cargo", "nextest", "--version"],
                    ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"]):
        inputs.append(output(command, text=True))
    return suite + "-" + hashlib.sha256(json.dumps(inputs, sort_keys=True).encode()).hexdigest()


def windows_key(suite, env, output=subprocess.check_output):
    # Unlike the PR path, this cache has no external source or image check.
    # The exact checkout binds the wrapper, recipes, lockfile and nextest pin.
    platform = [env[k] for k in ("RUNNER_OS", "RUNNER_ARCH", "ImageVersion", "RUSTUP_TOOLCHAIN")]
    if not all(platform):
        raise ValueError("Missing platform identity")
    sdk = {k: v for k, v in env.items() if k.upper().startswith((
        "IMAGEOS", "WINDOWSSDK", "VCTOOLS", "VCINSTALLDIR", "VSINSTALLDIR", "INCLUDE", "LIBPATH",
        "CXX", "LDFLAGS", "KSCRIPT_TEST_", "RUSTUP_HOME", "CARGO_HOME"))}
    checkout = output(["git", "rev-parse", "HEAD"], text=True).strip()
    identity = [checkout, platform, sdk, key(suite, env, output)]
    return "nextest-windows-" + suite + "-" + hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()


def receipt(path, identity):
    with path.open("rb") as stream:
        return identity + " " + hashlib.file_digest(stream, "sha256").hexdigest()


def store(target, identity):
    cache = target / "windows-cache"
    cache.mkdir()
    path = cache / "tests.tar.zst"
    shutil.copyfile(target / path.name, path)
    (cache / "receipt").write_text(receipt(path, identity), encoding="ascii")


def restore(target, identity):
    cache = target / "windows-cache"
    path = cache / "tests.tar.zst"
    if cache.is_symlink() or path.is_symlink() or not path.is_file() or not path.stat().st_size:
        return False
    if (cache / "receipt").read_text(encoding="ascii") != receipt(path, identity):
        return False
    path.replace(target / path.name)
    return True


if __name__ == "__main__":
    if sys.argv[1] == "windows-key":
        print("key=" + windows_key(sys.argv[2], os.environ))
    elif sys.argv[1] == "restore":
        if restore(Path("target"), sys.argv[2]):
            print("hit=true")
        else:
            print("Windows archive mismatch. Building locally.", file=sys.stderr)
    elif sys.argv[1] == "store":
        store(Path("target"), sys.argv[2])
    else:
        print("key=" + key(sys.argv[1], os.environ))
