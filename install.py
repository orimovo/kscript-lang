#!/usr/bin/env python3
"""Install a prebuilt KScript release for Linux, macOS or Windows."""
import argparse
from hashlib import sha256
from http.client import HTTPException
from io import BytesIO
import json
import os
from pathlib import Path
import platform
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile
from urllib.request import HTTPRedirectHandler, build_opener
from zipfile import BadZipFile, ZIP_DEFLATED, ZIP_STORED, ZipFile

VERSION = "0.1.0"
RELEASE = f"https://github.com/orimovo/kscript-lang/releases/download/v{VERSION}"
EXE = ".exe" if os.name == "nt" else ""
CLI = "kscript" + EXE
FORMATTER = "kscript-fmt" + EXE
MARKER = ".kscript-install"
MAX_BYTES = 32 * 1024 * 1024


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
    return (CLI,) if production else (CLI, FORMATTER)


class HttpsRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not newurl.startswith("https://"):
            raise ValueError("Insecure release redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(name, limit):
    url = f"{RELEASE}/{name}"
    with build_opener(HttpsRedirect).open(url, timeout=60) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"{name} exceeds the download limit")
    return data


def verified_archive(production):
    name = archive_name(production)
    manifest = download("SHA256SUMS", 64 * 1024).decode("ascii")
    matches = re.findall(rf"^([a-fA-F0-9]{{64}}) [ *]{re.escape(name)}\r?$", manifest, re.M)
    if len(matches) != 1:
        raise ValueError(f"Expected one SHA256SUMS entry for {name}")
    data = download(name, MAX_BYTES)
    if sha256(data).hexdigest() != matches[0].lower():
        raise ValueError(f"SHA-256 mismatch for {name}")
    return data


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
            path.chmod(0o755)


def verify_profile(stage, production):
    def run(command, argument, environment="prod"):
        return subprocess.check_output(
            [stage / command, argument], cwd=stage, timeout=15,
            env=dict(os.environ, KSCRIPT_ENV=environment),
        )

    if run(CLI, "--version").strip() != f"kscript {VERSION}".encode("ascii"):
        raise ValueError("Unexpected KScript version")
    info = json.loads(run(CLI, "context"))["result"]
    tools = info["toolLibraries"]
    dev = not production
    if (info["version"] != VERSION or info["host"] is not dev
            or tools["kscript/mcp"]["linked"] is not dev
            or tools["kscript/lsp"]["linked"] is not dev
            or tools["kscript/fmt"]["dispatch"] is not dev):
        raise ValueError("Unexpected KScript build profile")
    if dev:
        sample = stage / "smoke.kscript"
        sample.write_text("echo 21+21", encoding="ascii")
        result = json.loads(run(FORMATTER, sample.name, "dev"))
        sample.unlink()
        if result != {"schemaVersion": 1, "result": {"formatted": "echo 21 + 21"}}:
            raise ValueError("Unexpected KScript formatter result")


def check_destination(root):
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


def install(root, production):
    bin_dir = check_destination(root)
    data = verified_archive(production)
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root) as work:
        stage = Path(work) / "bin"
        stage.mkdir()
        unpack(data, stage, production)
        verify_profile(stage, production)
        (stage / MARKER).write_text(VERSION + "\n", encoding="ascii")
        check_destination(root)
        # Preserve the old installation even if restoring it fails on Windows.
        previous = root / (Path(work).name + ".previous")
        if bin_dir.exists():
            bin_dir.rename(previous)
        try:
            stage.rename(bin_dir)
        except OSError:
            if previous.exists():
                previous.rename(bin_dir)
            raise
        if previous.exists():
            shutil.rmtree(previous)
    print(f"Installed kscript {VERSION} in {bin_dir}")
    print("Run this command to add it to PATH in the current shell.")
    if os.name == "nt":
        quoted = str(bin_dir).replace("'", "''")
        print(f"$env:Path = '{quoted};' + $env:Path")
    else:
        print(f'export PATH={shlex.quote(str(bin_dir))}:"$PATH"')


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--root", type=Path, default=Path.home() / ".kscript",
                        help="Installation directory (default: ~/.kscript)")
    parser.add_argument("--production", action="store_true", help="Omit host, formatter, LSP and MCP")
    args = parser.parse_args()
    install(args.root.expanduser().resolve(), args.production)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, HTTPException, BadZipFile, subprocess.SubprocessError) as error:
        sys.exit(f"kscript install failed: {error}")
