"""Package and check prebuilt KScript executables for the current host."""
import argparse
from contextlib import contextmanager
import time
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import stat
import subprocess
import sys
import os
import re
import platform
import json
import tempfile
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
VERSION = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
EXE = ".exe" if os.name == "nt" else ""
CLI = "kscript" + EXE
FORMATTER = "kscript-fmt" + EXE
STYLES = "kscript-css" + EXE
VSIX = "kscript-ide.vsix"
SERVICES = "kscript-services" + EXE
CATALOG = ROOT / "target" / "kscript-libraries-v1.json"
EXTENSION = ROOT / "target" / VSIX
# A signed catalogue release adds its index and signature (tools/catalogue.py).
INDEX = ROOT / "target" / "kscript-registry-v1.json"
SIGNATURE = ROOT / "target" / "kscript-registry-v1.sig"
# The rights of the first-party libraries, when the index names them.
RIGHTS = ROOT / "target" / "kscript-rights-v1.json"
# The libraries, which a developer setup puts in the store.
BUNDLE = ROOT / "target" / "kscript-bundle-v1.zip"
MOST_SETUP = 32 * 1024 * 1024
# The lists of the library versions, with the variable that setup reads each by.
# A release has all of them or none.
LISTS = {name: ROOT / "target" / name for name in (
    "kscript-packages-v1.json", "kscript-withdrawn-v1.json", "kscript-rights-v2.json")}
LIST_VARIABLES = ("KSCRIPT_RELEASE_PACKAGES", "KSCRIPT_RELEASE_WITHDRAWN", "KSCRIPT_RELEASE_RIGHTS_V2")
# Programs of one catalogue release, so fetched beside it and not built here.
PROGRAM = ROOT / "target" / SERVICES
MAX_BYTES = 64 * 1024 * 1024


def archive_name(production):
    system, machine = platform.system(), platform.machine()
    os_name = {"Linux": "linux", "Darwin": "macos", "Windows": "windows"}.get(system)
    cpu = {"x86_64": "x64", "amd64": "x64", "x64": "x64",
           "aarch64": "arm64", "arm64": "arm64"}.get(machine.lower())
    if not os_name or not cpu:
        raise ValueError(f"Unsupported platform {system} {machine}")
    profile = "prod" if production else "dev"
    return f"kscript-{os_name}-{cpu}-{profile}.zip"


def binaries(production):
    if production:
        return (CLI,)
    check_release_catalogue()
    # Only a signed index says which program belongs to the catalogue.
    signed = (SERVICES, INDEX.name, SIGNATURE.name) if signed_catalogue() else ()
    rights = (RIGHTS.name,) if signed_rights() else ()
    return (CLI, FORMATTER, STYLES, VSIX, CATALOG.name, *signed, *rights, *signed_lists())


def signed_rights():
    """Whether the signed index names a list of rights, which is then here."""
    if not signed_catalogue():
        return False
    listed = json.loads(INDEX.read_bytes())["sha256"].get(RIGHTS.name)
    if listed is None:
        return False
    if RIGHTS.is_symlink() or not RIGHTS.is_file() or sha256(RIGHTS.read_bytes()).hexdigest() != listed:
        raise ValueError(f"{RIGHTS.name} is not the file that the signed index names")
    return True


def signed_lists():
    """The names of the lists of versions that the signed index names, all here."""
    if not signed_catalogue():
        return ()
    listed = json.loads(INDEX.read_bytes())["sha256"]
    if not any(name in listed for name in LISTS):
        return ()
    for name, path in LISTS.items():
        if path.is_symlink() or not path.is_file() or sha256(path.read_bytes()).hexdigest() != listed.get(name):
            raise ValueError(f"{name} is not the file that the signed index names")
    return tuple(LISTS)


def signed_bundle():
    """Whether the setup program carries the libraries that the signed index names."""
    if not signed_catalogue():
        return False
    named = json.loads(INDEX.read_bytes())["sha256"].get(BUNDLE.name)
    if named is None:
        return False
    if BUNDLE.is_symlink() or not BUNDLE.is_file() or sha256(BUNDLE.read_bytes()).hexdigest() != named:
        raise ValueError(f"{BUNDLE.name} is not the file that the signed index names")
    return True


def check_release_catalogue():
    # The offline test fixture must never ship. tools/catalogue.py marks it.
    if json.loads(CATALOG.read_bytes()).get("fixture") is not None:
        raise ValueError("Refusing to package the test fixture catalogue")


def services_asset():
    system, cpu = archive_name(False).split("-")[1:3]
    return f"kscript-services-{system}-{cpu}{EXE}"


def check_services(path):
    index = json.loads(INDEX.read_bytes())["sha256"]
    asset = services_asset()
    if not path.is_file():
        raise ValueError(f"Expected {path}: tools/catalogue.py fetch --services --output target")
    if index.get(asset) != sha256(path.read_bytes()).hexdigest():
        raise ValueError(f"{path} is not the {asset} of this catalogue")


def signed_catalogue():
    present = [path.is_file() and not path.is_symlink() for path in (INDEX, SIGNATURE)]
    if any(present) and not all(present):
        raise ValueError("Catalogue index and signature must be packaged together")
    return all(present)


PROGRAMS = {SERVICES: PROGRAM}
DATA = {VSIX: EXTENSION, CATALOG.name: CATALOG, INDEX.name: INDEX, SIGNATURE.name: SIGNATURE,
        RIGHTS.name: RIGHTS, **LISTS}


def unpack(data, stage, production):
    # Write only fixed, expected filenames. Never use paths from the archive.
    expected = binaries(production)
    with ZipFile(BytesIO(data)) as archive:
        entries = archive.infolist()
        if (sorted(item.orig_filename for item in entries) != sorted(expected)
                or sum(item.file_size for item in entries) > MAX_BYTES
                or any(not stat.S_ISREG(item.external_attr >> 16)
                       or item.compress_type not in (ZIP_STORED, ZIP_DEFLATED)
                       or item.flag_bits & 1 for item in entries)):
            raise ValueError("Unexpected files or metadata in release archive")
        for name in expected:
            path = stage / name
            path.write_bytes(archive.read(name))
            path.chmod(0o644 if name in DATA else 0o755)


def verify_profile(stage, production):
    def run(command, *arguments, environment="prod"):
        return subprocess.check_output(
            [stage / command, *arguments], cwd=stage, timeout=15,
            env=dict(os.environ, KSCRIPT_ENV=environment),
        )

    if run(CLI, "--version").strip() != f"kscript {VERSION}".encode("ascii"):
        raise ValueError("Unexpected KScript version")
    # The list of rights is read by a build with host support alone, which
    # production is not, so it has no file of it to carry.
    # Windows embeds install.ps1 for `kscript update`, which names the file in
    # the developer's downloads, so the bytes say nothing there.
    named = os.name != "nt" and RIGHTS.name.encode("ascii") in (stage / CLI).read_bytes()
    if production and named:
        raise ValueError("The production command reads the list of rights")
    info = json.loads(run(CLI, "context"))["result"]
    tools = info["toolLibraries"]
    dev = not production
    if (info["version"] != VERSION or info["host"] is not dev
            or tools["kscript/ide"]["linked"] is not dev
            or tools["kscript/debug"]["linked"] is not dev
            or tools["kscript/mcp"]["linked"] is not dev
            or tools["kscript/lsp"]["linked"] is not dev
            or tools["kscript/fmt"]["dispatch"] is not dev
            or ("docs" in info["commands"]) is not dev):
        raise ValueError("Unexpected KScript build profile")
    if dev:
        run(CLI, "--verify-libraries")
        sample = stage / "smoke.kscript"
        sample.write_text("echo 21+21", encoding="ascii")
        result = json.loads(run(FORMATTER, "--stdout", sample.name, "--json", environment="dev"))
        sample.unlink()
        if result != {"schemaVersion": 1, "result": {"formatted": "echo 21 + 21"}}:
            raise ValueError("Unexpected KScript formatter result")
        if run(STYLES, "--version").strip() != f"kscript-css {VERSION}".encode("ascii"):
            raise ValueError("Unexpected kscript-css version")


@contextmanager
def verification_directory():
    """Retry only cleanup when Windows still holds a just-run executable."""
    folder = tempfile.TemporaryDirectory()
    try:
        yield Path(folder.name).resolve()
    finally:
        for attempt in range(11):
            try:
                folder.cleanup()
                break
            except OSError as error:
                if getattr(error, "winerror", None) != 32 or attempt == 10:
                    raise
                time.sleep(min(0.01 * 2**attempt, 1))


def package(bin_dir, production):
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        for name in binaries(production):
            path = DATA.get(name) or PROGRAMS.get(name) or bin_dir / name
            if name == SERVICES:
                check_services(path)
            if path.is_symlink() or not path.is_file():
                raise ValueError(f"Expected a regular executable at {path}")
            # Fixed order, timestamp and permissions across builders.
            entry = ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = (stat.S_IFREG | (0o644 if name in DATA else 0o755)) << 16
            archive.writestr(entry, path.read_bytes(), compress_type=ZIP_DEFLATED)
    data = buffer.getvalue()
    with verification_directory() as stage:
        unpack(data, stage, production)
        verify_profile(stage, production)
    return data


def setup(bin_dir, dest, production, target=None):
    # All compilation happens on the publisher's builder. Every runtime file
    # travels inside the checked executable, including offline development tools.
    flags = ["rustc", "--edition=2024", "-Dwarnings", str(ROOT / "tools/setup.rs")]
    if target:
        flags.extend(["--target", target])
    if production:
        flags.extend(["--cfg", "production"])
    env = dict(os.environ, KSCRIPT_RELEASE_CATALOG=str(CATALOG), KSCRIPT_IDE_VSIX=str(EXTENSION), KSCRIPT_CLI=str((bin_dir / CLI).resolve()),
               KSCRIPT_FMT=str((bin_dir / FORMATTER).resolve()),
               KSCRIPT_CSS=str((bin_dir / STYLES).resolve()), KSCRIPT_VERSION=VERSION)
    if not production and signed_rights():
        flags.extend(["--cfg", "signed_rights"])
        env.update(KSCRIPT_RELEASE_RIGHTS=str(RIGHTS))
    if not production and signed_bundle():
        flags.extend(["--cfg", "signed_bundle"])
        env.update(KSCRIPT_RELEASE_BUNDLE=str(BUNDLE))
    if not production and signed_lists():
        flags.extend(["--cfg", "signed_lists"])
        env.update(zip(LIST_VARIABLES, map(str, LISTS.values())))
    if not production and signed_catalogue():
        flags.extend(["--cfg", "signed_catalogue"])
        env.update(KSCRIPT_RELEASE_INDEX=str(INDEX), KSCRIPT_RELEASE_SIGNATURE=str(SIGNATURE))
    with verification_directory() as directory:
        test = directory / ("verify" + EXE)
        subprocess.run([*flags, "--test", "-o", test], env=env, check=True)
        # Staging tests launch fresh executables. A parallel fork can briefly
        # inherit another test's open writer and make exec fail with ETXTBSY.
        subprocess.run([test, "--test-threads=1"], env=env, check=True, timeout=90)
    # MSVC can emit a neighbouring PDB even when symbols are stripped.
    # Stage on the same filesystem and promote only the installer.
    with tempfile.TemporaryDirectory(dir=dest.parent) as directory:
        installer = Path(directory) / dest.name
        subprocess.run([*flags, "-Copt-level=s", "-Cstrip=symbols", "-o", installer],
                       env=env, check=True)
        installer.replace(dest)
    print(f"{sha256(dest.read_bytes()).hexdigest()}  {dest.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=Path("target/release"))
    parser.add_argument("--output", type=Path, default=Path("target/dist"))
    parser.add_argument("--production", action="store_true", help="Package the feature-free CLI only")
    parser.add_argument("--target", choices=["x86_64-unknown-linux-musl"])
    args = parser.parse_args()
    if args.target and (not args.production or archive_name(True) != "kscript-linux-x64-prod.zip"):
        parser.error("The static target requires Linux x64 production packaging")
    name = archive_name(args.production)
    data = package(args.bin_dir, args.production)
    args.output.mkdir(parents=True, exist_ok=True)
    (args.output / name).write_bytes(data)
    print(f"{sha256(data).hexdigest()}  {name}")
    installer = name.replace("kscript-", "kscript-setup-").removesuffix(".zip") + EXE
    setup(args.bin_dir, args.output / installer, args.production, args.target)
    # `kscript update` of the releases so far refuses a larger setup. Only a
    # build with the publisher's key is one that a release offers.
    published = os.environ.get("KSCRIPT_CATALOGUE_PUBLIC_KEY")
    if published and (args.output / installer).stat().st_size > MOST_SETUP:
        raise ValueError(f"{installer} is larger than {MOST_SETUP} bytes")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        sys.exit(f"Packaging failed: {error}")
