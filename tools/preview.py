"""Rehearse an unsigned local KScript preview after cargo build --locked --release."""
import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
from zipfile import ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
CLI = "kscript.exe" if os.name == "nt" else "kscript"
BINARY = ROOT / "target/release" / CLI
EXAMPLE = ROOT / "examples/email.kscript"
ARCHIVE = "kscript-preview.zip"
CHECKSUM = ARCHIVE + ".sha256"


def package():
    """Use fixed timestamps, modes, order and uncompressed bytes on every host."""
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        for path, mode in ((BINARY, 0o755), (EXAMPLE, 0o644)):
            info = ZipInfo(path.name, (1980, 1, 1, 0, 0, 0))
            info.create_system = 3  # Unix permissions
            info.external_attr = (stat.S_IFREG | mode) << 16
            archive.writestr(info, path.read_bytes())
    return buffer.getvalue()


def checksum(data):
    return f"{sha256(data).hexdigest()}  {ARCHIVE}\n".encode("ascii")


def build(directory):
    data = package()
    directory.mkdir()
    (directory / ARCHIVE).write_bytes(data)
    (directory / CHECKSUM).write_bytes(checksum(data))


def checked_bytes(path, expected):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected a regular file for {path.name}")
    with path.open("rb") as source:
        data = source.read(len(expected) + 1)
    if data != expected:
        raise ValueError(f"Preview mismatch in {path.name}")
    return data


def verify(directory):
    if directory.is_symlink() or {p.name for p in directory.iterdir()} != {ARCHIVE, CHECKSUM}:
        raise ValueError("Unexpected preview files")
    # Rebuild from trusted local inputs. Even a replaced checksum cannot authorise
    # changed payloads, links, extra members or noncanonical paths in the ZIP.
    data = checked_bytes(directory / ARCHIVE, package())
    checked_bytes(directory / CHECKSUM, checksum(data))
    return data


def smoke(data):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp).resolve()
        cli = root / CLI
        with ZipFile(BytesIO(data)) as archive:
            cli.write_bytes(archive.read(CLI))
            (root / EXAMPLE.name).write_bytes(archive.read(EXAMPLE.name))
        cli.chmod(0o700)
        env = dict(os.environ, KSCRIPT_ENV="prod")
        context = subprocess.run(
            [cli, "context"], cwd=root, capture_output=True, check=True, timeout=15, env=env,
        )
        info = json.loads(context.stdout)["result"]
        if (info.get("environment") != "prod" or "mcp" not in info["commands"]
                or info["toolLibraries"]["kscript/mcp"]["linked"] is not False
                or info["toolLibraries"]["kscript/fmt"]["dispatch"] is not False):
            raise ValueError("Production preview must exclude the MCP library and formatter")
        run = subprocess.run(
            [cli, "run", EXAMPLE.name], cwd=root, capture_output=True, check=True, timeout=15, env=env,
        )
        expected = {"schemaVersion": 1, "result": {"output": "example.com"}}
        if run.stderr or json.loads(run.stdout) != expected:
            raise ValueError("Unexpected preview smoke result")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--out", type=Path, help="Keep the preview in a new directory")
    modes.add_argument("--verify", type=Path, help="Recheck a preview against this local build")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        directory = args.verify or args.out or Path(temp) / "preview"
        if not args.verify:
            build(directory)
        data = verify(directory)
        smoke(data)
        print(f"Unsigned preview verified, email smoke passed, SHA-256 {sha256(data).hexdigest()}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
