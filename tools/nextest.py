#!/usr/bin/env python3
"""Install the pinned cargo-nextest release into Cargo's bin directory."""
import hashlib
import http.client
import io
import os
import pathlib
import sys
import tarfile
import time
import urllib.error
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


def download(url):
    """Retry a server error, a time-out and a cut-off answer, each after a longer
    pause, before checking the pinned digest. Anything else is raised at once."""
    for wait in (2, 5, 15, None):
        try:
            with urllib.request.urlopen(url, timeout=15) as response:
                return response.read()
        except urllib.error.HTTPError as error:
            error.close()
            if wait is None or error.code < 500:
                raise
        except (TimeoutError, ConnectionResetError, http.client.IncompleteRead, urllib.error.URLError) as error:
            # A timeout during read is raised directly. On connect urllib
            # wraps it. Never accept partial bytes or retry a trust failure.
            reason = getattr(error, "reason", error)
            if wait is None or not isinstance(reason, (TimeoutError, ConnectionResetError, http.client.IncompleteRead)):
                raise
        time.sleep(wait)


def main():
    target, digest = PINS[sys.platform]
    url = (
        "https://github.com/nextest-rs/nextest/releases/download/"
        f"cargo-nextest-{VERSION}/cargo-nextest-{VERSION}-{target}.tar.gz"
    )
    cache = os.environ.get("KSCRIPT_TEST_DOWNLOADS")
    if cache:
        from ci_downloads import asset
        data = asset(cache, "nextest.tar.gz", 64 * 1024 * 1024, lambda: download(url))
    else:
        data = download(url)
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
        binary = member.read()
    if install(binary, dest):
        print(f"Installed cargo-nextest {VERSION}")
    else:
        print(f"cargo-nextest {VERSION} is already installed")


def install(binary, dest):
    """Put binary at dest; return False when dest already holds it.

    Jobs sharing a machine share Cargo's bin directory. On Windows a running
    executable cannot be replaced, so a job must not rewrite the binary
    another job is running: an identical file is left alone, and a new one is
    written beside it and moved into place.
    """
    if dest.is_file() and dest.read_bytes() == binary:
        return False
    tmp = dest.with_name(f"{dest.name}.{os.getpid()}.tmp")
    try:
        tmp.write_bytes(binary)
        tmp.chmod(0o755)
        os.replace(tmp, dest)
    finally:
        tmp.unlink(missing_ok=True)
    return True


if __name__ == "__main__":
    main()
