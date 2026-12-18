#!/usr/bin/env python3
"""Install the pinned cargo-nextest release into Cargo's bin directory."""
import hashlib
import io
import os
import pathlib
import sys
import tarfile
import urllib.request

VERSION = "0.9.154"
# platform: (target, SHA-256 of the release archive)
PINS = {
    "linux": (
        "x86_64-unknown-linux-gnu",
        "4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31",
    ),
    "darwin": (
        "universal-apple-darwin",
        "0418664e66de28e13d9e2cf8c3e0db947b2f59c6d5133c593538aef4e23f4ca8",
    ),
    "win32": (
        "x86_64-pc-windows-msvc",
        "f87b8ed439cdcee1a9d623a9535babf964ab02854904c8a25380d8bded267b40",
    ),
}


def main():
    target, digest = PINS[sys.platform]
    url = (
        "https://github.com/nextest-rs/nextest/releases/download/"
        f"cargo-nextest-{VERSION}/cargo-nextest-{VERSION}-{target}.tar.gz"
    )
    with urllib.request.urlopen(url, timeout=60) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != digest:
        sys.exit("cargo-nextest archive does not match its pinned digest")
    name = "cargo-nextest.exe" if sys.platform == "win32" else "cargo-nextest"
    home = pathlib.Path(os.environ.get("CARGO_HOME") or pathlib.Path.home() / ".cargo")
    dest = home / "bin" / name
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        member = archive.extractfile(name)
        if member is None:
            sys.exit("cargo-nextest archive holds no binary")
        dest.write_bytes(member.read())
    dest.chmod(0o755)
    print(f"Installed cargo-nextest {VERSION}")


if __name__ == "__main__":
    main()
