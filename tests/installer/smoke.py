"""Test release assets offline. Python and Rust are only used by publisher CI."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from urllib.request import urlopen
from zipfile import ZipFile

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tools"))
import dist

DIST = REPO / "target/dist"


def wait_for_windows(remove):
    """Windows can hold a program's file for a moment after the program was
    written or has ended. A file that stays held still fails."""
    for _ in range(50):
        try:
            return remove()
        except PermissionError:
            time.sleep(0.2)
    return remove()


class InstallSmoke(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="kscript test ")
        self.addCleanup(wait_for_windows, temp.cleanup)
        self.home = Path(temp.name).resolve()
        self.root = self.home / "my installation"
        self.bin = self.root / "bin"
        self.cli = self.bin / dist.CLI
        empty = self.home / "empty"
        empty.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("KSCRIPT_", "XDG_"))
                    and k not in {"ZDOTDIR", "BASH_ENV", "ENV", "HISTFILE"}}
        self.env.update(PATH=str(empty), HOME=str(self.home), USERPROFILE=str(self.home))

    def asset(self, prod):
        name = dist.archive_name(prod).replace("kscript-", "kscript-setup-")
        return DIST / (name.removesuffix(".zip") + dist.EXE)

    def test_release_upload_contains_only_archives_and_installers(self):
        expected = {DIST / dist.archive_name(prod) for prod in (False, True)}
        expected.update(self.asset(prod) for prod in (False, True))
        self.assertEqual(set(DIST.glob("kscript-*")), expected)

    def invoke(self, *args, ok=True, error=None, stdin=None, cwd=None, update=False):
        options = dict(cwd=cwd or self.home, env=self.env, timeout=40, input=stdin)
        if update:
            # Match the CLI's Command::status(): wait for the bootstrap, then
            # let the old CLI exit. Windows cleanup waits for that exit and
            # can inherit capture pipes, so waiting for EOF here deadlocks.
            with tempfile.TemporaryFile() as stdout, tempfile.TemporaryFile() as stderr:
                result = subprocess.run(args, stdout=stdout, stderr=stderr, **options)
                stdout.seek(0)
                stderr.seek(0)
                result.stdout = stdout.read()
                result.stderr = stderr.read()
        else:
            result = subprocess.run(args, capture_output=True, **options)
        self.last = result
        self.assertEqual(result.returncode == 0, ok, result)
        if error:
            self.assertIn(error.encode(), result.stderr)
        return result.stdout.decode().strip()

    def verify(self, prod):
        self.assertEqual(self.invoke(self.cli, "--version"), f"kscript {dist.VERSION}")
        self.assertIn("kscript update", self.invoke(self.cli, "help", "update"))
        expected = set(dist.binaries(prod))
        # Setup alone brings no services: the bootstrap downloads them.
        if not (self.bin / dist.SERVICES).exists():
            expected.discard(dist.SERVICES)
        # Setup keeps a signed index only when the CLI has a publisher key to
        # check it with. A build from source has none.
        if not prod and not self.invoke(self.cli, "--verify-libraries"):
            expected -= {dist.INDEX.name, dist.SIGNATURE.name, dist.RIGHTS.name, *dist.LISTS}
        self.assertEqual({p.name for p in self.bin.iterdir()}, {*expected, ".kscript-install"})
        with ZipFile(DIST / dist.archive_name(prod)) as bundle:
            for name in expected:
                self.assertEqual((self.bin / name).read_bytes(), bundle.read(name))
        tools = json.loads(self.invoke(self.cli, "context"))["result"]["toolLibraries"]
        for name in ("mcp", "lsp", "ide", "debug"):
            self.assertIs(tools["kscript/" + name]["linked"], not prod)
        program = self.home / "hello.kscript"
        program.write_text("echo 21+21")
        self.assertEqual(self.invoke(self.cli, program), "42")
        self.assertIn("kscript help build", self.invoke(self.cli, "--help"))
        self.assertIn("kscript ide install", self.invoke(self.cli, "ide"))
        if not prod:
            # Empty PATH on every release platform. The builder cannot call rustc.
            binary = self.home / ("hello-app" + dist.EXE)
            if not binary.exists():
                self.invoke(self.cli, "build", program, "--out", binary)
            self.assertEqual(self.invoke(binary), "42")
            formatted = self.invoke(self.cli, "fmt", program, "--env", "dev")
            self.assertEqual(json.loads(formatted)["result"]["formatted"], "echo 21 + 21")
            sheet = self.home / "theme.ks.css"
            sheet.write_text("a { color: {$brand}; }")
            self.invoke(self.cli, "css", sheet, "--var", "brand=red", "--env", "dev")
            self.assertEqual((self.home / "theme.css").read_text(), "a { color: red; }")
        else:
            self.assertNotIn(b"extension.vsixmanifest", self.cli.read_bytes())

    def test_developer_archive_pairs_current_editor_and_application_packages(self):
        self.invoke(self.asset(False), "--root", self.root)
        catalogue = json.loads((self.bin / dist.CATALOG.name).read_bytes())
        editor = self.bin / dist.VSIX
        self.assertEqual(sha256(editor.read_bytes()).hexdigest(), catalogue["ideSha256"])
        visible = json.loads(self.invoke(self.cli, "context"))["result"]["libraryCommands"]
        self.assertTrue(any(item["package"] == "kscript/chrome" and item["scope"] == "global" for item in visible))
        self.assertFalse(list(self.root.glob("chrome-*")))
        files = catalogue["files"]
        for name in ("auth", "service", "client", "web", "middleware", "component", "queue", "openapi", "sql", "ide"):
            manifest = json.loads(files[f"kscript-{name}/kscript.json"])
            self.assertEqual(manifest["name"], f"kscript/{name}")
            self.assertIn(f"kscript-{name}/src/index.kscript", files)
        with ZipFile(editor) as archive:
            extension = json.loads(archive.read("extension/package.json"))
            self.assertEqual(extension["version"], json.loads(files["kscript-ide/kscript.json"])["version"])
            commands = {item["command"] for item in extension["contributes"]["commands"]}
            self.assertTrue({"kscript.import", "kscript.make", "kscript.docs.popup"} <= commands)
        self.invoke(self.cli, "make", "app", "site", "--fullstack", "--database", "none")
        self.invoke(self.cli, "check", "--locked", cwd=self.home / "site")
        self.invoke(self.asset(True), "--root", self.root)
        for name in (dist.VSIX, dist.CATALOG.name, dist.FORMATTER, dist.STYLES):
            self.assertFalse((self.bin / name).exists(), name)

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

    def test_development_payloads_stay_out_of_production_and_standalones(self):
        self.invoke(self.asset(False), "--root", self.root)
        developer = self.cli.read_bytes()
        catalogue = json.loads((self.bin / dist.CATALOG.name).read_bytes())
        # The diagnostics registry puts every code in every build, so the
        # positive control is a development-only marker: the language server.
        # Verify it before checking the production archive.
        self.assertIn(b"textDocument/definition", developer)
        with ZipFile(DIST / dist.archive_name(True)) as archive:
            production = archive.read(dist.CLI)
        self.invoke(self.cli, "make", "app", "site", "--fullstack", "--database", "none")
        app = self.home / ("site-app" + dist.EXE)
        self.invoke(self.cli, "build", "main.kscript", "--out", app, "--locked",
                    cwd=self.home / "site")
        standalone = app.read_bytes()
        # Register an unrelated package without importing it. Its source,
        # constants and instructions must not be pulled into the server.
        site = self.home / "site"
        self.invoke(self.cli, "lib", "add", "kscript/graph", cwd=site)
        line = json.loads((site / "kscript.json").read_text(encoding="utf-8"))["dependencies"]["kscript/graph"]
        # A build with the publisher's key, as a release has, writes the line
        # alone and takes the library from the store that setup filled. One
        # without writes its folder.
        keyed = bool(self.invoke(self.cli, "--verify-libraries"))
        self.assertEqual("path" not in line, keyed, line)
        self.assertEqual((site / "libraries/kscript-graph/src/index.kscript").is_file(), not keyed)
        self.invoke(self.cli, "lock", "main.kscript", cwd=site)
        app.unlink()
        self.invoke(self.cli, "build", "main.kscript", "--out", app, "--locked", cwd=site)
        self.assertEqual(app.stat().st_size, len(standalone))
        if sys.platform != "darwin":  # macOS signs the rebuilt image separately.
            self.assertEqual(sha256(app.read_bytes()).digest(), sha256(standalone).digest())
        for label, payload in (("production", production), ("web application", standalone)):
            for marker in (b"extension.vsixmanifest", b"textDocument/definition",
                           b"kscript/workspaceFiles", b"sqlite3_open"):
                self.assertFalse(marker in payload, (label, marker))
        # Executables can carry compiled application instructions. The source
        # catalogue belongs only in the separate developer asset.
        for path, source in catalogue["files"].items():
            if path.endswith(".kscript") and len(source) >= 128:
                for label, payload in (("developer", developer), ("production", production),
                                       ("web application", standalone)):
                    self.assertFalse(source.encode() in payload, (label, path))
        # The library does load, in either form. Last, as this run writes locks.
        (site / "probe.kscript").write_text('import "kscript/graph" as graph\necho "loaded"\n', encoding="utf-8")
        self.assertIn("loaded", self.invoke(self.cli, "probe.kscript", cwd=site))

    def test_every_embedded_runtime_runs(self):
        # The CLI carries one prelinked runtime per kind and size of program.
        # A cross-linked one can be well formed and still fail to start.
        self.invoke(self.asset(False), "--root", self.root)
        self.invoke(self.cli, "make", "app", "--web", "site")
        site = self.home / "site"
        web = (site / "web.kscript").read_text(encoding="utf-8")
        imports = "".join(line + "\n" for line in web.splitlines() if line.startswith("import "))

        def words(size):  # Distinct text, so the program keeps all of it.
            parts = [f"{n:07d}," * 2500 for n in range(size // 20000 + 1)] if size else ["small"]
            names = "".join("{p%d}" % n for n in range(len(parts)))
            return "".join(f'let p{n} = "{part}"\n' for n, part in enumerate(parts)), names, "".join(parts)

        sizes = []
        for size in (0, 5000, 300000):
            source, names, text = words(size)
            (self.home / "pure.kscript").write_text(f'{source}echo "{names}"', encoding="utf-8")
            app = self.home / (f"pure{size}" + dist.EXE)
            self.invoke(self.cli, "build", "pure.kscript", "--out", app)
            self.assertEqual(self.invoke(app), text)
            sizes.append(app.stat().st_size)
        self.assertEqual(sizes, sorted(set(sizes)))

        sizes = []
        for size in (0, 300000):
            source, names, text = words(size)
            (site / "web.kscript").write_text(
                f'{imports}{source}let request = http.receive()\n'
                f'if not http.respond(request, request.status, "{names}") => throw Response "Send failed"\n',
                encoding="utf-8")
            app = site / (f"web{size}" + dist.EXE)
            self.invoke(self.cli, "lock", "web.kscript", cwd=site)
            self.invoke(self.cli, "build", "web.kscript", "--out", app, "--locked", cwd=site)
            sizes.append(app.stat().st_size)
            server = subprocess.Popen([app, "--listen", "127.0.0.1:0", "--serve"], cwd=site, text=True,
                                      stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
            try:
                ready = server.stderr.readline().strip()
                self.assertTrue(ready.startswith("LISTENING "), ready)
                with urlopen(f"http://{ready.removeprefix('LISTENING ')}/", timeout=20) as response:
                    self.assertEqual(response.read().decode(), text)
            finally:
                server.kill()
                server.communicate()
                wait_for_windows(app.unlink)
        self.assertLess(*sizes)

    def test_readme_quick_start(self):
        # Run the checked-in snippets with the actual installed developer CLI.
        # Never execute shell blocks from Markdown or give scripts host grants.
        self.invoke(self.asset(False), "--root", self.root)
        readme = (REPO / "README.md").read_text(encoding="utf-8")
        invoice, test, types = re.findall(r"^```kscript(?: fragment)?\n(.*?)^```$", readme, re.M | re.S)
        for name, source, expected in (("invoice", invoice, "example.com owes GBP37.50"),
                                       ("types", types, "joan at company 42")):
            path = self.home / (name + ".kscript")
            path.write_text(source, encoding="utf-8")
            self.assertEqual(self.invoke(self.cli, path), expected)
        self.invoke(self.cli, "make", "app", "demo")
        demo = self.home / "demo"
        binary = "hello" + dist.EXE
        self.invoke(self.cli, "lock", "main.kscript", cwd=demo)
        self.invoke(self.cli, "check", "main.kscript", "--locked", cwd=demo)
        self.assertEqual(self.invoke(self.cli, "main.kscript", cwd=demo), "Hello joan")
        self.invoke(self.cli, "build", "main.kscript", "--out", binary, "--locked", cwd=demo)
        self.assertEqual(self.invoke(demo / binary, cwd=demo), "Hello joan")
        (demo / "invoice.test.kscript").write_text(test, encoding="utf-8")
        result = json.loads(self.invoke(self.cli, "test", cwd=demo))["result"]
        self.assertEqual((result["passed"], result["failed"]), (2, 0))

    def test_another_service_over_a_running_one(self):
        """The installer brings a service that differs from the one that runs."""
        self.invoke(self.asset(False), "--root", self.root)
        running_one = self.bin / ("kscript-services" + dist.EXE)
        shutil.copy(self.cli, running_one)
        brought = self.home / "brought"
        brought.write_bytes(b"another release")
        before = {p.name: p.read_bytes() for p in self.bin.iterdir()}
        env = dict(self.env, KSCRIPT_SETUP_SERVICES=str(brought))
        with subprocess.Popen([running_one, "build", "example.kscript", "--session"], cwd=self.home,
                              env=self.env, stdin=subprocess.PIPE,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as running:
            time.sleep(1)
            self.assertIsNone(running.poll())
            result = subprocess.run([self.asset(False), "--root", self.root], cwd=self.home, env=env,
                                    capture_output=True, timeout=60)
            running.kill()
        self.assertFalse((self.root / ".kscript-setup").exists())
        if os.name == "nt":
            self.assertNotEqual(result.returncode, 0, result)
            self.assertIn(b"Stop the running site first", result.stderr)
            self.assertEqual({p.name: p.read_bytes() for p in self.bin.iterdir()}, before)
        else:
            self.assertEqual(result.returncode, 0, result)
            self.assertIn(b"Replaced the kscript-services", result.stdout)
            self.assertEqual(running_one.read_bytes(), b"another release")

    def test_refuse_unmanaged(self):
        self.bin.mkdir(parents=True)
        self.cli.write_bytes(b"existing")
        self.invoke(self.asset(False), "--root", self.root, ok=False)
        self.assertEqual(self.cli.read_bytes(), b"existing")

    # Windows can spend the full retry window on a provider running inside
    # bin. Give each mode its own home so both waits can start together.
    def test_active_bin_during_upgrade(self):
        for prod in (True, False):
            self.check_running_program(prod, self.bin, (True,))

    def test_active_bin_during_reinstall(self):
        for prod in (True, False):
            self.check_running_program(prod, self.bin, (False,))

    def test_upgrade_keeps_files_of_others_and_a_running_program(self):
        for prod in (True, False):
            self.check_running_program(prod, self.home, (True, False))

    def check_running_program(self, prod, cwd, updates):
        marker = self.bin / ".kscript-install"
        other = self.bin / ("kscript-services" + dist.EXE)
        settings = self.bin / "kscript-services.json"
        asset = self.asset(prod)
        profile = "prod" if prod else "dev"
        self.invoke(asset, "--root", self.root)
        # Any program that waits for input stands for the provider.
        shutil.copy(self.cli, other)
        settings.write_bytes(b"{}")
        program = other.read_bytes()
        for update in updates:
            with self.subTest(prod=prod, cwd=cwd.name, update=update):
                args = ["--root", self.root]
                if update:
                    marker.write_bytes(b"0.0.1\n")
                    args += ["--upgrade-from", "0.0.1", dist.VERSION, profile]
                self.cli.write_bytes(b"old")
                before = {p.name: p.read_bytes() for p in self.bin.iterdir()}
                with subprocess.Popen([other, "build", "example.kscript", "--session"], cwd=cwd,
                                      env=self.env, stdin=subprocess.PIPE,
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as running:
                    time.sleep(1)
                    self.assertIsNone(running.poll())
                    result = subprocess.run([asset, *args], cwd=self.home, env=self.env,
                                            capture_output=True, timeout=60)
                    self.assertIsNone(running.poll())
                    running.kill()
                if result.returncode and os.name == "nt" and cwd == self.bin:
                    print(f"refused while running in {cwd.name}, update={update}", file=sys.stderr)
                    self.assertEqual({p.name: p.read_bytes() for p in self.bin.iterdir()}, before)
                else:
                    self.assertEqual(result.returncode, 0, result)
                    self.assertNotEqual(self.cli.read_bytes(), b"old")
                self.assertEqual((other.read_bytes(), settings.read_bytes()), (program, b"{}"))
                self.assertFalse((self.root / ".kscript-setup").exists())
                # A refused run keeps the old program, so put a real one back.
                self.invoke(asset, "--root", self.root)
                self.assertEqual(self.cli.read_bytes(), program)
                self.assertEqual(marker.read_bytes(), f"{dist.VERSION}\n".encode())
                self.assertEqual((other.read_bytes(), settings.read_bytes()), (program, b"{}"))
        other.unlink()
        settings.unlink()

    def editor_stub(self):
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
    eprintln!("test editor warning");
}
""")
        return stub

    def test_developer_calls_editor_after_registering_library(self):
        stub = self.editor_stub()
        self.env["KSCRIPT_CODE"] = str(self.home / "absent")
        self.invoke(self.asset(False), "--developer", "--root", self.root, ok=False,
                    error="KS_EDITOR_MISSING")
        self.assertIn(b"CLI remains installed", self.last.stderr)
        self.verify(False)
        self.env["KSCRIPT_CODE"] = str(stub)
        for _ in range(2):
            summary = self.invoke(self.asset(False), "--developer", "--root", self.root)
            self.assertIn("KScript extension installed", summary)
            self.assertNotIn("schemaVersion", summary)
            self.assertIn(b"test editor warning", self.last.stderr)
            self.assertEqual((self.root / "tools/seen.vsix").read_bytes(),
                             dist.EXTENSION.read_bytes())
        self.invoke(self.cli, "ide", "install")
        self.invoke(self.asset(True), "--developer", "--root", self.root, ok=False)
        (self.bin / dist.VSIX).write_bytes(b"tampered")
        error = self.invoke(self.cli, "ide", "install", ok=False)
        self.assertEqual(json.loads(error)["diagnostics"][0]["code"], "KS_IDE_INTEGRITY")

    pinned = None

    def bootstrap(self, *args, ok=True, error=None, default_root=False, update=None, to="",
                  again=False, lines=lambda text: text):
        # Mock only the transfer. Record the release URL and requested bound
        # while exercising the real checksum, option and promotion paths.
        requests = self.home / "requests"
        requests.write_bytes(b"")
        if os.name == "nt":
            # Smoke tests must never change the Windows runner's user PATH.
            self.assertFalse(default_root)
            text = lines(self.repin((REPO / "install.ps1").read_text()))
            text = text[:text.index("function Get-KScriptAsset")] + """
function Get-KScriptAsset($Name, $Limit) {
    Add-Content -LiteralPath requests -Value "$base/$Name $Limit" -Encoding Ascii
    $dir = if ($base.Contains('kscript-lang/')) { 'lang' } else { 'libraries' }
    $source = Join-Path $dir $Name
    if ((Get-Item -LiteralPath $source).Length -gt $Limit) { throw "Oversized $Name" }
    Copy-Item -LiteralPath $source -Destination $temp
}
""" + text[text.index("function Get-VerifiedAsset"):]
            script = self.home / "install.ps1"
            script.write_text(text)
            flags = {"--production": "-Production", "--developer": "-Developer",
                     "--no-modify-path": "-NoModifyPath",
                     "--libraries-tag": "-LibrariesTag", "--rc": "-Rc"}
            command = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                       "-File", script, "-Root", self.root, *(flags.get(a, a) for a in args)]
            if update:
                command = ["powershell.exe", "-NoProfile", "-NonInteractive",
                           "-Command", "& {\n" + text + "\n} -Update"]
                self.env.update(KSCRIPT_UPDATE_CLI=str(self.cli),
                                KSCRIPT_UPDATE_VERSION=update[0], KSCRIPT_UPDATE_TARGET=to,
                                KSCRIPT_UPDATE_CPU=update[2], KSCRIPT_UPDATE_PROFILE=update[3])
                self.env.pop("KSCRIPT_UPDATE_AGAIN", None)
                if again:
                    self.env["KSCRIPT_UPDATE_AGAIN"] = "1"
        elif update:
            text = (REPO / "src/update.sh").read_text()
            text = text[:text.index("    curl -q")] + """
    echo "$3 $2" >> "$root/../requests"
    cp "$root/../lang/${3##*/}" "$1"
""" + text[text.index('    [ "$(wc -c'):]
            command = ["/bin/sh", "-es", "--", self.cli, *update, to,
                       *(["--again"] if again else [])]
        else:
            text = lines(self.repin((REPO / "install.sh").read_text()))
            text = text[:text.index("        curl -q")] + """
        echo "$base/$1 $2" >> requests
        case "$base" in */kscript-lang/*) dir=lang ;; *) dir=libraries ;; esac
        cp "$dir/$1" "$temp/$1"
""" + text[text.index('        [ "$(wc -c'):]
            root = [] if default_root else ["--root", self.root]
            command = ["sh", "-s", "--", *root, *args]
        self.env["PATH"] = os.environ["PATH"]
        self.invoke(*command, ok=ok, error=error, update=update is not None,
                    stdin=None if os.name == "nt" else text.encode())
        return requests.read_text().splitlines()

    def repin(self, text):
        # Stand in for cut_release.py: pin the mock release's catalogue.
        catalog = self.home / "libraries" / dist.CATALOG.name
        if not catalog.is_file():
            return text
        digest = self.pinned or sha256(catalog.read_bytes()).hexdigest()
        for pinned in re.findall(r"(?:pinned|candidate)_?[Ss]ha256 ?= ?'?([0-9a-f]{64})", text):
            text = text.replace(pinned, digest)
        return text

    def libraries(self):
        if not dist.signed_catalogue():
            return (dist.CATALOG, dist.EXTENSION)
        services = self.home / dist.services_asset()
        shutil.copyfile(dist.PROGRAM, services)
        rights = (dist.RIGHTS,) if dist.signed_rights() else ()
        lists = tuple(dist.LISTS[name] for name in dist.signed_lists())
        bundle = (dist.BUNDLE,) if dist.signed_bundle() else ()
        return (dist.CATALOG, dist.EXTENSION, dist.INDEX, dist.SIGNATURE, *rights, *lists, services, *bundle)

    def release(self, directory, *assets):
        folder = self.home / directory
        folder.mkdir(exist_ok=True)
        lines = []
        for asset in assets:
            shutil.copyfile(asset, folder / asset.name)
            lines.append(f"{sha256(asset.read_bytes()).hexdigest()}  {asset.name}\n")
        manifest = folder / "SHA256SUMS"
        manifest.write_bytes("".join(lines).encode())
        return manifest

    def test_the_installer_takes_a_candidate_only_when_asked(self):
        asset = self.asset(True)
        self.release("lang", asset)
        candidate = "99.0.0-rc.2"

        def lines(text):
            # As cut_release.py writes them, oldest first. The script's own
            # candidate is replaced, whether it names one or not.
            if os.name == "nt":
                text, found = re.subn(r"(?m)^\$candidate = '[^'\r\n]*'",
                                      f"$candidate = '{candidate}'", text)
            else:
                text = re.sub(r"(?m)^    candidate=.*\n", "", text)
                mark = "    # Release candidates that no final release has ended, oldest first.\n"
                found = text.count(mark)
                text = text.replace(
                    mark, f"{mark}    candidate=98.0.0-rc.1\n    candidate={candidate}\n")
            self.assertEqual(found, 1)
            return text

        flag = ["--production"]
        requests = self.bootstrap(*flag, lines=lines)
        self.assertTrue(requests[0].split()[0].endswith("/SHA256SUMS"))
        self.assertNotIn(candidate, requests[0])
        requests = self.bootstrap("--rc", *flag, lines=lines)
        self.assertIn(f"/v{candidate}/SHA256SUMS", requests[0])
        # A line that names no candidate is refused before anything is fetched.
        broken = lambda text: lines(text).replace(candidate, "99.0.0/../x")
        self.assertEqual(self.bootstrap("--rc", *flag, lines=broken, ok=False), [])

    def test_managed_update(self):
        marker = self.bin / ".kscript-install"
        for prod in (True, False):
            asset = self.asset(prod)
            self.invoke(asset, "--root", self.root)
            manifest = self.release("lang", asset)
            pin = manifest.parent / "install.sh"
            pin.write_text(f"    version={dist.VERSION}\nexit 77\n")
            target = asset.stem.split("-")[2:]
            self.env["KSCRIPT_HOME"] = str(self.home / "elsewhere")
            # Without a release the file is printed for the command to read, never run.
            self.assertEqual(len(self.bootstrap(update=(dist.VERSION, *target))), 1)
            self.assertEqual(self.last.stdout.replace(b"\r\n", b"\n").strip(),
                             pin.read_bytes().replace(b"\r\n", b"\n").strip())
            # Setup replaces an installation only with a newer release.
            for current in (dist.VERSION, "2147483647.2147483647.2147483647"):
                marker.write_bytes(f"{current}\n".encode())
                self.bootstrap(update=(current, *target), to=dist.VERSION, ok=False,
                               error="older managed installation")
            # Unless it is asked to put the release in use back.
            marker.write_bytes(f"{dist.VERSION}\n".encode())
            self.invoke(asset, "--root", self.root, "--upgrade-from", dist.VERSION, dist.VERSION,
                        target[2], "--again", update=True)
            # What `kscript update --force` runs: the release in use, fetched and
            # checked as any other. A damaged command is what a person repairs so.
            current = (dist.VERSION, *target)
            self.cli.unlink()
            self.cli.write_bytes(b"damaged")
            requests = self.bootstrap(update=current, to=dist.VERSION, again=True)
            self.assertEqual(len(requests), 2)
            self.assertEqual(self.invoke(self.cli, "--version"), f"kscript {dist.VERSION}")
            # A download that does not match its sum is refused, again or not.
            sums = manifest.read_bytes()
            manifest.write_bytes(b"0" * 64 + sums[64:])
            self.bootstrap(update=current, to=dist.VERSION, again=True, ok=False,
                           error="SHA-256 mismatch")
            manifest.write_bytes(sums)

            old = ("0.0.1", *target)
            marker.write_bytes(b"0.0.1\n")
            self.assertEqual(self.bootstrap(update=old, to="../0.0.2", ok=False), [])
            checksums = manifest.read_bytes()
            manifest.write_bytes(checksums * 2)
            requests = self.bootstrap(update=old, to=dist.VERSION, ok=False, error="SHA256SUMS")
            self.assertEqual(len(requests), 1)
            manifest.write_bytes(checksums)
            payload = manifest.parent / asset.name
            payload.write_bytes(b"not an installer")
            self.bootstrap(update=old, to=dist.VERSION, ok=False, error="SHA-256 mismatch")
            self.assertEqual(marker.read_bytes(), b"0.0.1\n")
            self.verify(prod)
            self.release("lang", asset)
            # Keep the previous CLI image live throughout promotion. Windows
            # must move it aside and delete it only once its process exits.
            with subprocess.Popen([self.cli, "build", "example.kscript", "--session"],
                                  cwd=self.home, env=self.env, stdin=subprocess.PIPE) as running:
                self.env["KSCRIPT_UPDATE_PID"] = str(running.pid)
                self.assertIsNone(running.poll())
                requests = self.bootstrap(update=old, to=dist.VERSION)
                self.assertIsNone(running.poll())
                self.assertIn(f"/v{dist.VERSION}/{asset.name} ", requests[-1])
                self.assertEqual(marker.read_bytes(), f"{dist.VERSION}\n".encode())
            work = self.root / ".kscript-setup"
            for _ in range(100):
                if not work.exists():
                    break
                time.sleep(0.1)
            if work.exists():
                self.fail(f"{asset.name} left {list(work.iterdir())} after CLI exit: {self.last}")
            self.assertFalse((self.home / "elsewhere").exists())
            self.verify(prod)

    @unittest.skipIf(os.name == "nt", "POSIX startup files")
    def test_zsh_developer_bootstrap_persists_once_without_sourcing(self):
        self.release("lang", self.asset(False))
        self.release("libraries", *self.libraries())
        dot = self.home / "zsh settings"
        dot.mkdir()
        self.env.update(SHELL="/bin/zsh", ZDOTDIR=str(dot),
                        KSCRIPT_CODE=str(self.editor_stub()))
        rc = dot / ".zshrc"
        sentinel = ': > "$HOME/sourced"'
        rc.write_text(sentinel)
        for _ in range(2):
            self.bootstrap("--developer", default_root=True)
            self.assertNotIn(b"schemaVersion", self.last.stdout)
            self.assertIn(b"export PATH=", self.last.stdout)
            self.assertFalse((self.home / "sourced").exists())
        self.assertTrue(rc.read_text().startswith(sentinel + "\n"))
        self.assertFalse((self.home / ".zshrc").exists())
        for name in (".zshrc", ".zprofile"):
            self.assertEqual((dot / name).read_text().count("# KScript"), 1)

        # Start from a clean PATH. The login and interactive startup files
        # can both run without introducing duplicate entries.
        self.env["PATH"] = "/usr/bin:/bin"
        command = 'kscript --version && printf "%s\\n" "$PATH"'
        if zsh := shutil.which("zsh"):
            launches = [(zsh, flag, command) for flag in ("-ic", "-lc", "-lic")]
        else:
            launches = [("/bin/sh", "-c", '. "$ZDOTDIR/.zprofile"; . "$ZDOTDIR/.zshrc"; ' + command)]
        for launch in launches:
            lines = self.invoke(*launch).splitlines()
            self.assertEqual(lines[-2], f"kscript {dist.VERSION}")
            self.assertEqual(lines[-1].split(":").count(str(self.home / ".kscript/bin")), 1)
        self.assertTrue((self.home / "sourced").exists())

    @unittest.skipIf(os.name == "nt", "POSIX startup files")
    def test_bash_login_and_interactive_path(self):
        self.env.update(SHELL="/bin/bash", PATH="/usr/bin:/bin")
        login = self.home / ".bash_login"
        login.write_text("# keep")
        profile = self.home / ".profile"
        profile.write_text("# not selected")
        self.invoke(self.asset(True))
        self.assertFalse((self.home / ".bash_profile").exists())
        self.assertEqual(profile.read_text(), "# not selected")
        for name in (".bash_login", ".bashrc"):
            self.assertIn("# KScript", (self.home / name).read_text())
        for flag in ("-lc", "-ic"):
            result = self.invoke("/bin/bash", flag, "kscript --version")
            self.assertEqual(result.splitlines()[-1], f"kscript {dist.VERSION}")

    @unittest.skipIf(os.name == "nt", "POSIX startup files")
    def test_sh_quoting_and_no_path_changes_for_custom_root_or_opt_out(self):
        self.env["SHELL"] = "/bin/sh"
        prod = self.asset(True)
        self.release("lang", prod)
        self.bootstrap("--production", "--no-modify-path", default_root=True)
        self.env["PATH"] = "/usr/bin:/bin"
        custom = self.home / "bin ' $(touch injected)"
        summary = self.invoke(prod, "--root", custom)
        self.assertFalse((self.home / ".profile").exists())
        activation = summary.splitlines()[-1]
        result = self.invoke("/bin/sh", "-c", activation + "; kscript --version")
        self.assertEqual(result, f"kscript {dist.VERSION}")
        self.assertFalse((self.home / "injected").exists())
        self.invoke(prod)
        result = self.invoke("/bin/sh", "-c", '. "$HOME/.profile"; kscript --version')
        self.assertEqual(result, f"kscript {dist.VERSION}")
        self.env["PATH"] = str(self.home / ".kscript/bin")
        self.assertNotIn("export PATH=", self.invoke(prod))

    @unittest.skipIf(os.name == "nt", "POSIX startup files")
    def test_linked_profile_left_untouched(self):
        self.env["SHELL"] = "/bin/sh"
        other = self.home / "other"
        other.write_text("keep")
        (self.home / ".profile").symlink_to(other)
        self.invoke(self.asset(True), error="refusing a linked")
        self.assertEqual(other.read_text(), "keep")

    @unittest.skipIf(os.name == "nt", "POSIX startup files")
    def test_fish_path(self):
        config = self.home / "fish settings"
        self.env.update(SHELL="/usr/bin/fish", XDG_CONFIG_HOME=str(config), PATH="/usr/bin:/bin")
        for _ in range(2):
            self.assertIn("set -gx PATH", self.invoke(self.asset(True)))
        script = config / "fish/conf.d/kscript.fish"
        self.assertEqual(script.read_text().count("# KScript"), 1)
        if fish := shutil.which("fish"):
            self.assertEqual(self.invoke(fish, "-c", "kscript --version"), f"kscript {dist.VERSION}")

    @unittest.skipUnless(os.name == "nt", "Windows user PATH")
    def test_user_path_merge_preserves_expansion_and_avoids_duplicates(self):
        # Exercise the embedded function with an in-memory stand-in. Never
        # open the Windows runner's actual environment registry key.
        helper = (REPO / "tools/setup/path.ps1").read_text()
        script = helper + r"""
$key = [PSCustomObject]@{ Value = '%USERPROFILE%\tools;D:\old'; Writes = 0 }
$key | Add-Member ScriptMethod GetValue { return $this.Value }
$key | Add-Member ScriptMethod GetValueKind { return [Microsoft.Win32.RegistryValueKind]::ExpandString }
$key | Add-Member ScriptMethod SetValue {
    param($name, $value, $kind)
    if ($name -ne 'Path' -or $kind -ne 'ExpandString') { throw 'Changed registry type' }
    $this.Value = $value
    $this.Writes++
}
$bin = Join-Path $env:USERPROFILE '.kscript\bin'
Add-KScriptUserPath $key $bin
Add-KScriptUserPath $key ($bin.ToUpperInvariant())
if ($key.Writes -ne 1 -or $key.Value -cne ($bin + ';%USERPROFILE%\tools;D:\old')) { throw 'Wrong PATH' }
$key.Value = 'D:\old;%USERPROFILE%\.kscript\bin\'
Add-KScriptUserPath $key $bin
if ($key.Writes -ne 1) { throw 'Duplicate expanded entry' }
"""
        self.env["PATH"] = os.environ["PATH"]
        self.invoke("powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script)

    def test_bootstrap_production(self):
        prod = self.asset(True)
        manifest = self.release("lang", prod)
        script = (REPO / "install.sh").read_text()
        final = re.search(r"(?m)^    version=(\S+)", script)[1]
        newest = [final, *re.findall(r"(?m)^    candidate=(\S+)", script)][-1]

        def expected(version):
            base = f"https://github.com/orimovo/kscript-lang/releases/download/v{version}"
            return [f"{base}/SHA256SUMS 65536", f"{base}/{prod.name} 33554432"]

        self.assertEqual(self.bootstrap("--production", "--no-modify-path"), expected(final))
        self.verify(True)
        self.assertEqual(self.bootstrap("--rc", "--production"), expected(newest))
        line = manifest.read_bytes()
        manifest.write_bytes(line * 2)
        self.bootstrap("--production", ok=False, error="SHA256SUMS")
        manifest.write_bytes(line)
        (manifest.parent / prod.name).write_bytes(b"corrupt")
        self.bootstrap("--production", ok=False, error="SHA-256 mismatch")
        self.verify(True)

    def test_bootstrap_development(self):
        self.release("lang", self.asset(False))
        self.release("libraries", *self.libraries())
        base = "https://github.com/orimovo/kscript-libraries/releases"

        pinned = re.search(r"pinned_tag=(\S+)", (REPO / "install.sh").read_text())[1]
        default = "download/" + pinned

        def expected(channel, signed=False):
            rights = ((dist.RIGHTS.name, 262144),) if dist.signed_rights() else ()
            index = (("kscript-registry-v1.json", 16384), ("kscript-registry-v1.sig", 64),
                     *rights,
                     # In the order in which the bootstrap asks for them.
                     *((name, limit) for name, limit in (("kscript-rights-v2.json", 262144),
                       ("kscript-withdrawn-v1.json", 262144), ("kscript-packages-v1.json", 4194304))
                       if name in dist.signed_lists()),
                     (dist.services_asset(), 33554432),
                     *(((dist.BUNDLE.name, 33554432),) if dist.signed_bundle() else ()))
            return [f"{base}/{channel}/{name} {limit}" for name, limit in
                    (("SHA256SUMS", 65536), ("kscript-libraries-v1.json", 16777216),
                     ("kscript-ide.vsix", 131072), *(index if signed else ()))]

        self.assertEqual(self.bootstrap()[2:], expected(default, signed=dist.signed_catalogue()))
        self.verify(False)
        self.assertEqual((self.bin / dist.SERVICES).exists(), dist.signed_catalogue())

        # --rc takes the catalogue that the candidate was tested with.
        script = (REPO / "install.sh").read_text()
        key = "candidate_tag" if re.search(r"(?m)^    candidate=", script) else "pinned_tag"
        newest = "download/" + re.search(rf"{key}=(\S+)", script)[1]
        self.assertEqual(self.bootstrap("--rc")[2:], expected(newest, signed=dist.signed_catalogue()))

        # Publish a newer package and a distinct VSIX in the mock release.
        # Both must replace the offline snapshots on the next installation.
        editor = self.home / dist.VSIX
        shutil.copyfile(dist.EXTENSION, editor)
        with ZipFile(editor, "a") as archive:
            archive.comment = b"Updated library release"
        catalog = self.home / dist.CATALOG.name
        data = json.loads(dist.CATALOG.read_bytes())
        key = "kscript-graph/kscript.json"
        graph = json.loads(data["files"][key])
        graph["version"] = "0.9.8"
        data["files"][key] = json.dumps(graph)
        data["ideSha256"] = sha256(editor.read_bytes()).hexdigest()
        catalog.write_bytes(json.dumps(data).encode())
        self.release("libraries", catalog, editor)
        if self.invoke(self.cli, "--verify-libraries"):
            # Only the publisher can sign the changed release.
            self.bootstrap(ok=False, error="--verify-libraries")
            self.verify(False)
            return
        self.env["KSCRIPT_CODE"] = str(self.editor_stub())
        self.assertEqual(self.bootstrap("--developer")[2:], expected(default))
        self.assertEqual((self.root / "tools/seen.vsix").read_bytes(), editor.read_bytes())
        added = json.loads(self.invoke(self.cli, "lib", "add", "kscript/graph@latest"))
        self.assertEqual(added["result"]["version"], graph["version"])

        # The default refuses a catalogue other than the pinned one.
        self.pinned = "0" * 64
        self.bootstrap(ok=False, error="catalogue does not match")
        # Nor may the pinned digest satisfy the check from another file's line.
        manifest = self.home / "libraries/SHA256SUMS"
        listed = manifest.read_bytes()
        for decoy in ("kscript-libraries-v1xjson", "kscript-libraries-v1.json.bak"):
            manifest.write_bytes(listed + f"{self.pinned}  {decoy}\n".encode())
            self.bootstrap(ok=False, error="catalogue does not match")
        manifest.write_bytes(listed)
        self.pinned = None

        tag = "catalog/1234567.2"
        self.assertEqual(self.bootstrap("--libraries-tag", tag)[2:], expected("download/" + tag))
        self.assertEqual((self.bin / catalog.name).read_bytes(), catalog.read_bytes())

    def test_bootstrap_rejects_invalid_libraries(self):
        self.release("lang", self.asset(False))
        manifest = self.release("libraries", dist.CATALOG, dist.EXTENSION)
        lines = manifest.read_bytes().splitlines(keepends=True)
        for i, asset in enumerate((dist.CATALOG, dist.EXTENSION)):
            with self.subTest(asset=asset.name):
                manifest.write_bytes(lines[1 - i])
                self.bootstrap(ok=False, error="SHA256SUMS")
                manifest.write_bytes(b"".join(lines) + lines[i])
                self.bootstrap(ok=False, error="SHA256SUMS")
                manifest.write_bytes(b"".join(lines))
                payload = manifest.parent / asset.name
                payload.write_bytes(asset.read_bytes() + b"\n")
                self.bootstrap(ok=False, error="SHA-256 mismatch")
                shutil.copyfile(asset, payload)
        self.assertFalse(self.bin.exists())

    def test_bootstrap_rejects_incompatible_release_before_promotion(self):
        self.invoke(self.asset(True), "--root", self.root)
        self.release("lang", self.asset(False))
        catalog = self.home / dist.CATALOG.name
        data = json.loads(dist.CATALOG.read_bytes())
        data["files"]["kscript-io/src/index.kscript"] += "\n"
        catalog.write_bytes(json.dumps(data).encode())
        self.release("libraries", catalog, dist.EXTENSION)
        self.bootstrap(ok=False)
        self.verify(True)

    def test_bootstrap_rejects_invalid_options_before_download(self):
        for args in (("--catalog", "file"), ("--editor", "file"),
                     ("--production", "--libraries-tag", "catalog/1.2"),
                     ("--libraries-tag", "catalog/../latest"),
                     ("--libraries-tag", "catalog/1.2.3"),
                     ("--libraries-tag", "catalog/.1"),
                     ("--libraries-tag", "other/1.2")):
            with self.subTest(args=args):
                self.assertEqual(self.bootstrap(*args, ok=False), [])


def run_isolated(suite, workers):
    # Every case owns a temporary home and environment. Only the input
    # archives are shared. Keep results separate and print in discovery order.
    from concurrent.futures import ThreadPoolExecutor
    from io import StringIO

    def run(test):
        output = StringIO()
        result = unittest.TextTestRunner(stream=output, verbosity=2).run(test)
        return output.getvalue(), result.wasSuccessful()

    def cases(tests):
        for test in tests:
            if isinstance(test, unittest.TestSuite):
                yield from cases(test)
            else:
                yield test

    outcomes = []
    with ThreadPoolExecutor(max_workers=workers) as pool:
        for output, passed in pool.map(run, cases(suite)):
            print(output, file=sys.stderr, end="")
            outcomes.append(passed)
    return bool(outcomes) and all(outcomes)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=DIST)
    parser.add_argument("--workers", type=int, choices=(1, 3), default=1)
    options = parser.parse_args()
    DIST = options.dist.resolve()
    if options.workers > 1:
        suite = unittest.defaultTestLoader.loadTestsFromModule(sys.modules[__name__])
        sys.exit(0 if run_isolated(suite, options.workers) else 1)
    unittest.main(argv=[sys.argv[0]], verbosity=2)
