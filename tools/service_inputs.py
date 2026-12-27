"""Stage the standalone libraries service for Preflight on a Linux runner."""
from hashlib import sha256
from pathlib import Path
import os
import shutil
import tomllib


def stage(root, destination):
    # Do not narrow the key for workspaces, local dependencies, build scripts
    # or links. Leave those builds in the original, commit-keyed checkout.
    source = root / "services"
    if any(os.path.lexists(root / name) for name in (
            "Cargo.toml", "Cargo.lock", ".cargo", "rust-toolchain", "rust-toolchain.toml",
    )) or source.is_symlink():
        return None
    files = sorted(source.rglob("*"))
    if any(p.is_symlink() for p in files) or not (source / "Cargo.lock").is_file():
        return None
    manifest = tomllib.loads((source / "Cargo.toml").read_text(encoding="utf-8"))
    if ("workspace" in manifest or "build" in manifest["package"]
            or (source / "build.rs").exists() or (source / ".cargo").exists()):
        return None
    packages = tomllib.loads((source / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    if [p["name"] for p in packages if "source" not in p] != ["kscript-services"]:
        return None

    # Compile only this directory, outside both repositories. A new external
    # include cannot accidentally read unkeyed files from the libraries checkout.
    shutil.copytree(source, destination)
    digest = sha256()
    for path in files:
        if path.is_file():
            relative = path.relative_to(source)
            staged = destination / relative
            digest.update(os.fsencode(relative) + b"\0")
            digest.update(staged.stat().st_mode.to_bytes(4, "big"))
            digest.update(sha256(staged.read_bytes()).digest())
    return digest.hexdigest()


if __name__ == "__main__":
    key = stage(Path("target/libraries-main"), Path(os.environ["RUNNER_TEMP"]) / "scurry-service")
    if key:
        print("key=" + key)
