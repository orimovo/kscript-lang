"""Package and check prebuilt KScript executables for the current host."""
import argparse
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import install


def package(bin_dir, production):
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        for name in install.binaries(production):
            path = bin_dir / name
            if path.is_symlink() or not path.is_file():
                raise ValueError(f"Expected a regular executable at {path}")
            # Fixed order, timestamp and permissions across builders.
            entry = ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = (stat.S_IFREG | 0o755) << 16
            archive.writestr(entry, path.read_bytes(), compress_type=ZIP_DEFLATED)
    data = buffer.getvalue()
    with tempfile.TemporaryDirectory() as temp:
        stage = Path(temp).resolve()
        install.unpack(data, stage, production)
        install.verify_profile(stage, production)
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=Path("target/release"))
    parser.add_argument("--output", type=Path, default=Path("target/dist"))
    parser.add_argument("--production", action="store_true", help="Package the feature-free CLI only")
    args = parser.parse_args()
    name = install.archive_name(args.production)
    data = package(args.bin_dir, args.production)
    args.output.mkdir(parents=True, exist_ok=True)
    (args.output / name).write_bytes(data)
    print(f"{sha256(data).hexdigest()}  {name}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        sys.exit(f"Packaging failed: {error}")
