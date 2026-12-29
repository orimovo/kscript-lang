#!/usr/bin/env python3
"""Runs install.ps1 against release hosts that redirect (tests/support/releases.py).

Windows PowerShell on Windows, and pwsh elsewhere when it is there. The run is
given the stand-in as its proxy and accepts its certificate, so nothing leaves
the machine. What is downloaded and checked is up to the script itself.
"""
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
WINDOWS = os.name == "nt"
WRAPPER = """
$ErrorActionPreference = 'Stop'
# A compiled callback: a script block has no runspace on the thread that asks.
Add-Type -TypeDefinition @'
public static class StandIn {
    public static void Trust() {
        System.Net.ServicePointManager.ServerCertificateValidationCallback = (a, b, c, d) => true;
    }
}
'@
[StandIn]::Trust()
[Net.WebRequest]::DefaultWebProxy = [Net.WebProxy]::new($env:https_proxy)
try { & $env:KSCRIPT_TEST_SCRIPT -Production -NoModifyPath -Root $env:KSCRIPT_TEST_ROOT }
catch { [Console]::Out.WriteLine($_.Exception.Message); exit 1 }
"""


def run(work, shell, name, asset, digest, downgrade):
    files = work / name
    files.mkdir()
    sums = ""
    for cpu in ("x64", "arm64"):
        file = f"kscript-setup-windows-{cpu}-prod.exe"
        (files / file).write_bytes(asset)
        sums += f"{digest}  {file}\n"
    (files / "SHA256SUMS").write_bytes(sums.encode())
    command = [shell, "-NoProfile", "-NonInteractive", "-EncodedCommand",
               base64.b64encode(WRAPPER.encode("utf-16-le")).decode()]
    env = {"KSCRIPT_TEST_SCRIPT": str(ROOT / "install.ps1"), "KSCRIPT_TEST_ROOT": str(work / "home")}
    if not WINDOWS:
        env["PROCESSOR_ARCHITECTURE"] = "AMD64"
    plan = {"command": command, "folder": str(files), "downgrade": downgrade, "env": env}
    done = subprocess.run([sys.executable, "-B", ROOT / "tests/support/releases.py", json.dumps(plan)],
                          check=True, capture_output=True, timeout=90)
    return json.loads(done.stdout)


def main():
    shell = shutil.which("powershell" if WINDOWS else "pwsh")
    assert shell, "no PowerShell"
    # A program that ends with 1 when given the installer's options, so that the
    # message shows the verified download was started.
    # Named by its folder: Git has another whoami on some PATHs.
    asset = (Path(os.environ["SystemRoot"], "System32", "whoami.exe").read_bytes() if WINDOWS
             else b"not a Windows program\n")
    digest = hashlib.sha256(asset).hexdigest()
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)

        seen = run(work, shell, "follows", asset, digest, False)
        # Each of the two files is asked for, redirected and asked for again.
        assert len(seen["https"]) == 4 and seen["http"] == [], seen
        assert "Insecure" not in seen["output"] and "mismatch" not in seen["output"], seen
        if WINDOWS:
            assert "KScript installer exited with 1" in seen["output"], seen
        print("ok follows-https")

        seen = run(work, shell, "plain", asset, digest, True)
        assert seen["code"] != 0 and "Insecure release redirect" in seen["output"], seen
        assert seen["https"] == ["SHA256SUMS"] and seen["http"] == [], seen
        print("ok refuses-plain-http")

        seen = run(work, shell, "changed", asset, "0" * 64, False)
        assert seen["code"] != 0 and "SHA-256 mismatch" in seen["output"], seen
        assert "exited with" not in seen["output"] and seen["http"] == [], seen
        print("ok refuses-changed-file")


if __name__ == "__main__":
    main()
