"""Build and transfer the native executables used by read-only package checks."""
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import zipfile

INTEL = "x86_64-apple-darwin"
DARWIN = "aarch64-apple-darwin"
MUSL = "x86_64-unknown-linux-musl"
LIMIT = 128 * 1024 * 1024
# As the release builds the production command (docs/performance.md).
SMALLER = "-Cllvm-args=--inlinehint-threshold=50"


def smaller():
    return {"RUSTFLAGS": f"{os.environ.get('RUSTFLAGS', '')} {SMALLER}".strip()}


def recipe(profile, system, arch, *, native_ci=True):
    if (system, arch) == ("macOS", "ARM64") and profile in ("intel-dev", "intel-minimal"):
        command, flags = recipe(profile.removeprefix("intel-"), "macOS", "X64", native_ci=native_ci)
        return command + ["--target", INTEL], flags
    if profile in ("macos-prod", "macos-dev") and (system, arch) == ("Linux", "X64"):
        command, flags = recipe("minimal" if profile == "macos-prod" else "dev", "macOS", "X64", native_ci=False)
        return command + ["--target", DARWIN], flags
    command = ["bash", "tools/debian12.sh"] if system == "Linux" else []
    command += ["cargo", "build", "--locked", "--release"]
    flags = {}
    if profile == "dev":
        command += ["--features", "host,mcp,fmt,lsp,debug,ide,fast-build", "--bins"]
        if arch == "X64" and system in ("Linux", "Windows"):
            flags = {"CARGO_PROFILE_RELEASE_LTO": "thin", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16"}
            # Leave room for the offline catalogue and installer in the 32 MiB download.
            if system == "Linux":
                flags["CARGO_PROFILE_RELEASE_OPT_LEVEL"] = "z"
                flags["CARGO_PROFILE_RELEASE_CODEGEN_UNITS"] = "4"
        elif native_ci and (system, arch) in (("Linux", "ARM64"), ("Windows", "ARM64"), ("macOS", "X64")):
            # Package checks exercise all developer tools without size optimisation.
            flags = {"CARGO_PROFILE_RELEASE_LTO": "off", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "64",
                     "CARGO_PROFILE_RELEASE_OPT_LEVEL": "1"}
        elif system == "macOS" and arch == "X64":
            flags = {"CARGO_PROFILE_RELEASE_LTO": "off", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16"}
    elif profile == "minimal":
        command.append("--no-default-features")
        if arch == "ARM64" or system == "macOS":
            command += ["--bin", "kscript"]
    elif profile == "static" and (system, arch) == ("Linux", "X64"):
        command += ["--no-default-features", "--bin", "kscript", "--target", MUSL]
        flags = smaller()
    else:
        raise ValueError("Unexpected CI profile")
    return command, flags


def identity(command, flags):
    settings = {k: v for k, v in os.environ.items() if k.startswith((
        "RUSTC", "RUSTFLAGS", "CARGO_PROFILE_", "CARGO_BUILD_", "CARGO_TARGET_", "CARGO_ENCODED_RUSTFLAGS",
        "KSCRIPT_FAST_TARGET", "KSCRIPT_CATALOG", "CC", "CFLAGS", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"))}
    if DARWIN in command:
        # macos_cross.py exports these after downloading the pinned linker.
        # Verify its build paths on save and derive them without downloads on restore.
        sdk = Path("target/macos-cross").resolve()
        settings.setdefault("SDKROOT", str(sdk))
        settings.setdefault("CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER", str(sdk / "macos-clang"))
        settings.setdefault("CC_aarch64_apple_darwin", str(sdk / "macos-clang"))
    # Scurry also checks the runner image, CPU, repository inputs and workflow,
    # including the pinned Debian image and catalogue digest.
    values = [str(Path.cwd()), command, flags, settings]
    if INTEL in command:
        values.append(subprocess.check_output(["xcodebuild", "-version"], text=True))
        values.append(subprocess.check_output(["xcrun", "--show-sdk-version"], text=True))
    for tool in ("rustc", "cargo"):
        values.append(subprocess.check_output([tool, "-vV"], text=True))
    return "ci-profile-" + hashlib.sha256(json.dumps(values, sort_keys=True).encode()).hexdigest()


def names(profile, system):
    ext = ".exe" if system == "Windows" else ""
    binaries = ("kscript", "kscript-fmt", "kscript-css") if profile in ("dev", "macos-dev", "intel-dev") else ("kscript",)
    return [name + ext for name in binaries]


def pack(path, folder, expected):
    with zipfile.ZipFile(path, "w") as archive:
        for name in expected:
            source = folder / name
            if source.is_symlink() or not source.is_file() or not 0 < source.stat().st_size <= LIMIT:
                raise ValueError("Invalid executable")
            archive.write(source, name)


def install(path, folder, expected):
    # Never extract archive paths. Validate the complete set before publishing
    # anything, including when the ARM job switches from production to dev.
    with zipfile.ZipFile(path) as archive, tempfile.TemporaryDirectory(dir=path.parent) as stage:
        if archive.namelist() != expected:
            raise ValueError("Unexpected binaries")
        for item in archive.infolist():
            if (not 0 < item.file_size <= LIMIT or item.compress_type != zipfile.ZIP_STORED
                    or stat.S_IFMT(item.external_attr >> 16) not in (0, stat.S_IFREG)):
                raise ValueError("Invalid executable")
            output = Path(stage) / item.filename
            output.write_bytes(archive.read(item))
            output.chmod(0o755)
        folder.mkdir(parents=True, exist_ok=True)
        for name in expected:
            (Path(stage) / name).replace(folder / name)


def main(mode, profile):
    system = os.environ["RUNNER_OS"]
    arch = os.environ["RUNNER_ARCH"]
    path = Path("target") / f"preflight-{profile}.zip"
    if mode == "install" and (system, arch) == ("macOS", "X64") and profile in ("intel-dev", "intel-minimal"):
        # The native verifier installs the cross-build into its normal release directory.
        return install(path, Path("target/release"), names(profile, system))
    command, flags = recipe(profile, system, arch, native_ci=mode != "build-full")
    target = command[command.index("--target") + 1] if "--target" in command else ""
    folder = Path("target") / target / "release"
    if mode in ("build", "build-full"):
        subprocess.run(command, env=dict(os.environ, **flags), check=True)
    elif mode in ("save", "restore"):
        if mode == "save":
            pack(path, folder, names(profile, system))
        print("key=" + identity(command, flags))
    elif mode == "install":
        install(path, folder, names(profile, system))
    else:
        raise ValueError("Unexpected CI profile operation")


if __name__ == "__main__":
    main(*sys.argv[1:])
