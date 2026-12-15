"""Test release assets offline. Python and Rust are only used by publisher CI."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools"))
import dist

DIST = REPO / "target/dist"


class InstallSmoke(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="kscript test ")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.root = self.home / "my installation"
        self.bin = self.root / "bin"
        self.cli = self.bin / dist.CLI
        empty = self.home / "empty"
        empty.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("KSCRIPT_")}
        self.env.update(PATH=str(empty), HOME=str(self.home), USERPROFILE=str(self.home))

    def asset(self, prod):
        name = dist.archive_name(prod).replace("kscript-", "kscript-setup-")
        return DIST / (name.removesuffix(".zip") + dist.EXE)

    def invoke(self, *args, ok=True):
        result = subprocess.run(args, cwd=self.home, env=self.env,
                                timeout=40, capture_output=True)
        self.assertEqual(result.returncode == 0, ok, result)
        return result.stdout.decode().strip()

    def verify(self, prod):
        self.assertEqual(self.invoke(self.cli, "--version"), f"kscript {dist.VERSION}")
        self.assertEqual({p.name for p in self.bin.iterdir()},
                         {*dist.binaries(prod), ".kscript-install"})
        with ZipFile(DIST / dist.archive_name(prod)) as bundle:
            for name in dist.binaries(prod):
                self.assertEqual((self.bin / name).read_bytes(), bundle.read(name))
        tools = json.loads(self.invoke(self.cli, "context"))["result"]["toolLibraries"]
        for name in ("mcp", "lsp", "ide", "debug"):
            self.assertIs(tools["kscript/" + name]["linked"], not prod)
        program = self.home / "hello.kscript"
        program.write_text("echo 21+21")
        self.assertEqual(self.invoke(self.cli, program), "42")
        if not prod:
            formatted = self.invoke(self.cli, "fmt", program, "--env", "dev")
            self.assertEqual(json.loads(formatted)["result"]["formatted"], "echo 21 + 21")
        else:
            self.assertNotIn(b"extension.vsixmanifest", self.cli.read_bytes())

    def test_native_install_without_tools(self):
        for prod in (False, True, True, False):
            self.invoke(self.asset(prod), "--root", self.root)
            self.verify(prod)
            keep = self.root / "preserve"
            if keep.exists():
                self.assertEqual(keep.read_bytes(), b"user settings")
            else:
                keep.write_bytes(b"user settings")
        self.invoke(self.cli, "lib", "add", "kscript/test")
        (self.home / "math.test.kscript").write_text(
            'import "kscript/test" as test\nfn testSum() { test.equal(21+21, 42) }')
        self.assertEqual(json.loads(self.invoke(self.cli, "test"))["result"]["passed"], 1)

    def test_refuse_unmanaged(self):
        self.bin.mkdir(parents=True)
        self.cli.write_bytes(b"existing")
        self.invoke(self.asset(False), "--root", self.root, ok=False)
        self.assertEqual(self.cli.read_bytes(), b"existing")

    def test_developer_calls_editor_after_registering_library(self):
        # Build a fake editor once on the builder, never in the installer.
        stub = self.home / ("code" + dist.EXE)
        subprocess.run(["rustc", "--edition=2024", "-o", stub, "-"], check=True, input=b"""
use std::{env,fs,path::Path};
fn main() {
    let a:Vec<_> = env::args().skip(1).collect();
    assert_eq!(a.len(),3);
    assert_eq!(a[0],"--install-extension");
    assert_eq!(a[2],"--force");
    assert!(Path::new("ide.json").is_file());
    fs::copy(&a[1],"seen.vsix").unwrap();
}
""")
        self.env["KSCRIPT_CODE"] = str(self.home / "absent")
        self.invoke(self.asset(False), "--developer", "--root", self.root, ok=False)
        self.verify(False)
        self.env["KSCRIPT_CODE"] = str(stub)
        for _ in range(2):
            self.invoke(self.asset(False), "--developer", "--root", self.root)
            self.assertEqual((self.root / "tools/seen.vsix").read_bytes(),
                             dist.EXTENSION.read_bytes())
        self.invoke(self.cli, "ide", "install")
        self.invoke(self.asset(True), "--developer", "--root", self.root, ok=False)
        (self.bin / dist.VSIX).write_bytes(b"tampered")
        error = self.invoke(self.cli, "ide", "install", ok=False)
        self.assertEqual(json.loads(error)["diagnostics"][0]["code"], "KS_IDE_INTEGRITY")

    def test_bootstrap(self):
        # Substitute just the downloader with local release bytes. Keep the
        # real platform, checksum, argument handling and promotion path.
        prod = self.asset(True)
        payload = self.home / prod.name
        shutil.copyfile(prod, payload)
        manifest = self.home / "SHA256SUMS"
        line = f"{sha256(payload.read_bytes()).hexdigest()}  {prod.name}\n"
        manifest.write_bytes(line.encode())
        if os.name == "nt":
            text = (REPO / "install.ps1").read_text()
            text = text[:text.index("function Get-KScriptAsset")] + """
function Get-KScriptAsset($Name, $Limit) {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $Name) -Destination $temp
}
""" + text[text.index("\ntry {"):]
            script = self.home / "install.ps1"
            script.write_text(text)
            command = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                       "-File", script, "-Production", "-Root", self.root]
        else:
            text = (REPO / "install.sh").read_text()
            text = text[:text.index("    download()")] + """
    download() { cp "./$1" "$temp/$1"; }
""" + text[text.index("    download SHA256SUMS"):]
            script = self.home / "install.sh"
            script.write_text(text)
            command = ["sh", script, "--production", "--root", self.root]
        self.env["PATH"] = os.environ["PATH"]
        self.invoke(*command)
        self.verify(True)
        manifest.write_bytes((line + line).encode())
        self.invoke(*command, ok=False)
        manifest.write_bytes(line.encode())
        payload.write_bytes(b"corrupt")
        self.invoke(*command, ok=False)
        self.verify(True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=DIST)
    DIST = parser.parse_args().dist.resolve()
    unittest.main(argv=[sys.argv[0]], verbosity=2)
