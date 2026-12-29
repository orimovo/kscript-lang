#!/usr/bin/env python3
"""Runs install.sh where there is no curl, with Wget2 and with BusyBox as wget.

GNU Wget 1 is in tests/downloads.rs. Needs wget2 and busybox. The release host is
a stand-in on loopback (tests/support/releases.py), so nothing leaves the machine.
"""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
SETUP = '#!/bin/sh\necho "$@" >"$KSCRIPT_TEST_MARK"\n'
TOOLS = ("uname", "mktemp", "rm", "wc", "sha256sum", "chmod", "sh")


def script(path, text):
    path.write_text(text)
    path.chmod(0o700)


def check(work, name, wget, downgrade, installs, asked, says="", env={}, **plan):
    tools, mark = work / name, work / (name + "-installed")
    tools.mkdir()
    for tool in TOOLS:
        (tools / tool).symlink_to(shutil.which(tool))
    wget(tools / "wget")
    command = ["/bin/sh", str(ROOT / "install.sh"), "--production", "--root", str(work / "home")]
    plan |= {"command": command, "folder": str(work / "files"), "downgrade": downgrade,
             "env": {"KSCRIPT_TEST_MARK": str(mark), "PATH": str(tools), **env}}
    done = subprocess.run([sys.executable, "-B", ROOT / "tests/support/releases.py", json.dumps(plan)],
                          check=True, capture_output=True, timeout=90)
    seen = json.loads(done.stdout)
    assert (seen["code"] == 0) == installs and mark.exists() == installs, (name, seen)
    assert seen["http"] == [] and asked(seen["https"]), (name, seen)
    assert says in seen["output"], (name, seen)
    print("ok", name)


def main():
    wget2, busybox = shutil.which("wget2"), shutil.which("busybox")
    assert wget2 and busybox, "install wget2 and busybox"
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        files = work / "files"
        files.mkdir()
        digest = hashlib.sha256(SETUP.encode()).hexdigest()
        sums = ""
        for cpu in ("x64", "arm64"):
            name = f"kscript-setup-linux-{cpu}-prod"
            (files / name).write_text(SETUP)
            sums += f"{digest}  {name}\n"
        (files / "SHA256SUMS").write_text(sums)

        def wrapped(before, option):
            def make(path):
                script(path, f'#!/bin/sh\n[ "$1" != --version ] || exec "{wget2}" --version\n'
                             f'{before}exec "{wget2}" "$@" --ca-certificate="$CURL_CA_BUNDLE" {option}\n')
            return make

        # The stand-in host is reached as a proxy, which the installer does not
        # have with Wget2. This gives it to Wget2 alone and keeps its options.
        proxied = wrapped('export https_proxy="$KSCRIPT_TEST_PROXY"\n', "--proxy=on")
        # Bound to loopback, a direct connection cannot leave the machine, and
        # the stand-in would still hear one made through the proxy.
        kept = wrapped("", "--bind-address=127.0.0.1")
        names = ("https_proxy", "http_proxy", "HTTPS_PROXY", "HTTP_PROXY")
        unset = dict.fromkeys(names)

        check(work, "wget2", proxied, False, True, lambda paths: len(paths) >= 4, env=unset)
        check(work, "wget2-to-plain-http", proxied, True, False,
              lambda paths: paths == ["SHA256SUMS"], "Could not download SHA256SUMS", env=unset)
        # A proxy that only a start file of Wget2 names.
        for start_file in ("user", "system"):
            check(work, f"wget2-ignores-{start_file}-file", kept, False, False, lambda paths: paths == [],
                  "Could not download SHA256SUMS", env=unset, rc_proxy=start_file)
        for name in names:
            check(work, f"wget2-refuses-{name}", lambda path: path.symlink_to(wget2), False, False,
                  lambda paths: paths == [], "Install curl", env={**unset, name: "http://127.0.0.1:1"})
        check(work, "busybox", lambda path: path.symlink_to(busybox), False, False,
              lambda paths: paths == [], "cannot keep a download on HTTPS")


if __name__ == "__main__":
    main()
