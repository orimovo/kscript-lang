"""Bind Preflight to the suite, toolchain, absolute paths and build settings."""
import hashlib
import json
import os
from pathlib import Path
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


if __name__ == "__main__":
    print("key=" + key(sys.argv[1], os.environ))
