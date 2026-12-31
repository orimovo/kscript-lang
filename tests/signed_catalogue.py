"""Build the developer CLI with a throwaway publisher key and give it catalogues to refuse.

A release does the same with the real key. Needs OpenSSL 3 and the catalogue
that tools/catalogue.py fetched into target/. Run: python3 -B tests/signed_catalogue.py
"""
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import dist  # noqa: E402
from catalogue import CATALOG, EDITOR, INDEX, REGISTRY, SIGNATURE, load_pin  # noqa: E402

FEATURES = "host,lsp,mcp,fmt,debug,ide,fast-build"


class Publisher:
    """An Ed25519 key that exists only in this test's folder."""

    def __init__(self, folder, name):
        self.key = folder / f"{name}.pem"
        self.openssl("genpkey", "-algorithm", "ed25519", "-out", self.key)
        der = self.openssl("pkey", "-in", self.key, "-pubout", "-outform", "DER")
        self.public = der[-32:].hex()

    @staticmethod
    def openssl(*args):
        return subprocess.run(["openssl", *args], check=True, capture_output=True, timeout=30).stdout

    def sign(self, index):
        self.openssl("pkeyutl", "-sign", "-inkey", self.key, "-rawin", "-in", index, "-out", index.with_name(SIGNATURE))


class SignedCatalogue(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        folder = tempfile.TemporaryDirectory()
        cls.addClassCleanup(folder.cleanup)
        cls.root = Path(folder.name)
        cls.publisher, cls.stranger = (Publisher(cls.root, name) for name in ("publisher", "stranger"))
        subprocess.run(["cargo", "build", "--locked", "--features", FEATURES, "--bins"], cwd=ROOT,
                       check=True, env=os.environ | {"KSCRIPT_CATALOGUE_PUBLIC_KEY": cls.publisher.public})
        cls.cli = cls.root / "kscript"
        for name in ("kscript", "kscript-fmt", "kscript-css"):
            shutil.copy(ROOT / "target/debug" / name, cls.root)
        cls.catalogue = (ROOT / "target" / CATALOG).read_bytes()

    def setUp(self):
        self.bin = Path(tempfile.mkdtemp(dir=self.root))
        os.link(self.cli, self.bin / "kscript")
        shutil.copy(ROOT / "target" / EDITOR, self.bin)
        (self.bin / CATALOG).write_bytes(self.catalogue)
        self.publish(self.publisher)

    def publish(self, publisher, **changes):
        index = dict(schemaVersion=1, registry=REGISTRY, channel="prerelease", tag="catalog/900.1",
                     sha256={CATALOG: sha256(self.catalogue).hexdigest()}) | changes
        (self.bin / INDEX).write_text(json.dumps(index, separators=(",", ":")))
        publisher.sign(self.bin / INDEX)

    def run_cli(self, *args, **env):
        clean = {k: v for k, v in os.environ.items() if not k.startswith("KSCRIPT_")}
        return subprocess.run([self.bin / "kscript", *args], capture_output=True, text=True, timeout=60,
                              cwd=self.bin, env=clean | {"KSCRIPT_HOME": str(self.bin / "home")} | env)

    def refused(self, *args, **env):
        for command in (["--verify-libraries"], ["lib", "add", "kscript/html", "--json"]):
            result = self.run_cli(*command, **env)
            self.assertNotEqual(result.returncode, 0, command)
            self.assertIn("KS_CATALOG_SIGNATURE", result.stdout + result.stderr, command)
        self.assertFalse((self.bin / "libraries").exists())

    def test_the_publishers_catalogue_is_accepted_and_named(self):
        result = self.run_cli("--verify-libraries")
        self.assertEqual((result.returncode, result.stdout.strip()), (0, "catalog/900.1"), result.stderr)
        added = self.run_cli("lib", "add", "kscript/html", "--json")
        self.assertEqual(added.returncode, 0, added.stdout + added.stderr)
        self.assertTrue((self.bin / "libraries").is_dir())

    def test_a_catalogue_without_an_index_or_signature_is_refused(self):
        for names in ((SIGNATURE,), (INDEX,), (INDEX, SIGNATURE)):
            with self.subTest(missing=names):
                self.publish(self.publisher)
                for name in names:
                    (self.bin / name).unlink()
                self.refused()

    def test_a_strangers_signature_is_refused(self):
        self.publish(self.stranger)
        self.refused()

    def test_a_change_after_signing_is_refused(self):
        index = self.bin / INDEX
        index.write_text(index.read_text().replace("catalog/900.1", "catalog/901.1"))
        self.refused()
        self.publish(self.publisher)
        with (self.bin / CATALOG).open("ab") as catalogue:
            catalogue.write(b"\n")
        self.refused()

    def test_a_signed_index_for_something_else_is_refused(self):
        for changes in (dict(registry="someone/else"), dict(channel="nightly"), dict(tag="v1.0.0"),
                        dict(sha256={}), dict(schemaVersion=2), dict(extra=True)):
            with self.subTest(**changes):
                self.publish(self.publisher, **changes)
                self.refused()

    def test_the_installer_passes_its_own_tests_with_a_signed_catalogue(self):
        # Setup runs them while a release is packaged. They cover an update of an
        # installation from before signing, which a release meets for the first time.
        self.publish(self.publisher, tag=load_pin()["tag"])
        setup = self.bin / "setup"
        with mock.patch.multiple(dist, INDEX=self.bin / INDEX, SIGNATURE=self.bin / SIGNATURE):
            dist.setup(self.root, setup, production=False)
        home = self.bin / "home"
        subprocess.run([setup, "--root", home, "--no-modify-path"], check=True, capture_output=True, timeout=60)
        for name in (CATALOG, INDEX, SIGNATURE):
            self.assertEqual((home / "bin" / name).read_bytes(), (self.bin / name).read_bytes())

    def test_a_catalogue_named_by_the_environment_is_checked_too(self):
        other = self.bin / "other"
        other.mkdir()
        shutil.move(self.bin / CATALOG, other / CATALOG)
        self.refused(KSCRIPT_CATALOG=str(other / CATALOG))


class ListsOnFirstUse(unittest.TestCase):
    """A computer with the binary and a clone, as a CI runner or an image is: the
    command that downloads a library fetches the signed lists first."""

    @classmethod
    def setUpClass(cls):
        SignedCatalogue.setUpClass.__func__(cls)

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp(dir=self.root))
        self.served = self.folder / "served"
        libraries = self.served / "libraries"
        libraries.mkdir(parents=True)
        files = {"kscript.json": '{"schemaVersion":1,"name":"kscript/probe","kind":"library","version":"1.0.0",'
                                 '"exports":{".":"src/index.kscript"}}',
                 "src/index.kscript": 'export fn made(): string => "made"\n'}
        lines = "".join(f"{sha256(t.encode()).hexdigest()}  {len(t.encode())}  {p}\n" for p, t in sorted(files.items()))
        digest, size = "k1:" + sha256(lines.encode()).hexdigest(), sum(len(t.encode()) for t in files.values())
        body = json.dumps({"files": files, "format": 1, "name": "kscript/probe", "version": "1.0.0"},
                          separators=(",", ":"), sort_keys=True).encode()
        claim = self.folder / "claim"
        claim.write_text(f"kscript-package-v1\nkscript/probe\n1.0.0\n{digest}\n{size}\n{sha256(body).hexdigest()}\n")
        signature = self.signature(claim).hex()
        (libraries / "package.kspkg").write_bytes(f"kscript-package-v1 {signature}\n".encode() + body)
        entry = {"digest": digest, "size": size, "file": sha256(body).hexdigest()}
        self.lists = {
            "kscript-packages-v1.json": {"schemaVersion": 1, "kscript": ">=0.1.0",
                                         "packages": {"kscript/probe": {"1.0.0": entry}}},
            "kscript-withdrawn-v1.json": {"schemaVersion": 1, "withdrawn": []},
        }
        self.publish()
        self.project = self.folder / "project"
        self.project.mkdir()
        line = {"pin": {"version": "1.0.0", "digest": digest, "size": size}}
        (self.project / "kscript.json").write_text(
            json.dumps({"schemaVersion": 1, "dependencies": {"kscript/probe": line}}))
        (self.project / "main.kscript").write_text('import "kscript/probe" as _p\necho _p.made()\n')
        shutil.copy(self.cli, self.folder / "kscript")

    def signature(self, file):
        return self.publisher.openssl("pkeyutl", "-sign", "-inkey", self.publisher.key, "-rawin", "-in", file)

    def publish(self, publisher=None):
        libraries = self.served / "libraries"
        for name, data in self.lists.items():
            (libraries / name).write_text(json.dumps(data))
        index = json.dumps(dict(
            schemaVersion=1, registry=REGISTRY, channel="prerelease", tag="catalog/9000.1",
            sha256={name: sha256((libraries / name).read_bytes()).hexdigest() for name in self.lists}),
            separators=(",", ":"))
        signed = self.folder / "index"
        signed.write_text(index)
        key = (publisher or self.publisher).key
        signature = self.publisher.openssl("pkeyutl", "-sign", "-inkey", key, "-rawin", "-in", signed)
        (libraries / "kscript-newest-v1").write_bytes(f"{signature.hex()}\n{index}".encode())

    def run_cli(self, *args):
        """In an empty store each time, against the stand-in releases."""
        home = self.folder / "home"
        shutil.rmtree(home, ignore_errors=True)
        shutil.rmtree(self.project / ".kscript", ignore_errors=True)
        home.mkdir()
        plan = {"command": [str(self.folder / "kscript"), *args], "folder": str(self.served / "libraries"), "cwd": str(self.project),
                "downgrade": False, "redirect": False, "env": {"HOME": str(home), "KSCRIPT_HOME": str(home / "kscript")}}
        done = subprocess.run([sys.executable, "-B", ROOT / "tests/support/releases.py", json.dumps(plan)],
                              check=True, capture_output=True, timeout=90,
                              env={k: v for k, v in os.environ.items() if not k.startswith("KSCRIPT_")})
        return json.loads(done.stdout)

    def test_a_command_that_downloads_fetches_the_lists_it_lacks(self):
        for command in (["run", "main.kscript"], ["check", "main.kscript"], ["lock", "main.kscript"]):
            seen = self.run_cli(*command)
            self.assertEqual(seen["code"], 0, seen)
            self.assertIn("kscript-newest-v1", seen["https"], seen)
            self.assertIn("fetching the library lists", seen["output"])
        seen = self.run_cli("build", "main.kscript", "--out", "program", "--locked")
        self.assertEqual(seen["code"], 0, seen)
        self.assertIn("package.kspkg", seen["https"])

    def mixed(self, withdrawn=False):
        """Adds a library that the project keeps in a folder, imported first."""
        manifest = ('{"schemaVersion":1,"name":"kscript/first","kind":"library","version":"1.0.0",'
                    '"exports":{".":"src/index.kscript"}}')
        source = 'export fn first(): string => "first"\n'
        folder = self.project / "libraries/kscript-first"
        (folder / "src").mkdir(parents=True)
        (folder / "kscript.json").write_text(manifest, newline="\n")
        (folder / "src/index.kscript").write_text(source, newline="\n")
        data = json.loads((self.project / "kscript.json").read_text())
        data["dependencies"]["kscript/first"] = {"path": "libraries/kscript-first", "pin": {
            "version": "1.0.0", "sourceSha256": sha256(source.encode()).hexdigest(),
            "manifestSha256": sha256(manifest.encode()).hexdigest()}}
        (self.project / "kscript.json").write_text(json.dumps(data))
        (self.project / "main.kscript").write_text(
            'import "kscript/first" as _f\nimport "kscript/probe" as _p\necho _f.first() + _p.made()\n')
        if withdrawn:
            files = {"kscript.json": manifest, "src/index.kscript": source}
            lines = "".join(f"{sha256(t.encode()).hexdigest()}  {len(t.encode())}  {p}\n"
                            for p, t in sorted(files.items()))
            self.lists["kscript-withdrawn-v1.json"]["withdrawn"] = [{
                "name": "kscript/first", "version": "1.0.0",
                "digest": "k1:" + sha256(lines.encode()).hexdigest(), "reason": "It leaks."}]
            self.publish()

    def test_the_first_run_of_a_mixed_project_has_the_lists_for_both(self):
        self.mixed()
        for command in (["check", "main.kscript"], ["run", "main.kscript"]):
            seen = self.run_cli(*command)
            self.assertEqual(seen["code"], 0, seen)

    def test_a_withdrawn_library_in_a_folder_is_refused_on_the_first_run(self):
        self.mixed(withdrawn=True)
        for command in (["check", "main.kscript"], ["run", "main.kscript"]):
            seen = self.run_cli(*command)
            self.assertNotEqual(seen["code"], 0, seen)
            self.assertIn("KS_LIBRARY_WITHDRAWN", seen["output"], seen)

    def test_lists_that_cannot_be_had_are_asked_for_once(self):
        (self.served / "libraries/kscript-newest-v1").unlink()
        for name in ("a", "b", "c"):
            (self.project / f"{name}.test.kscript").write_text(
                f'import "kscript/probe" as _p\nfn test{name.upper()}() {{\n    assert(_p.made() == "made")\n}}\n')
        for command in (["test"], ["test", "--parallel"], ["lib", "get"]):
            seen = self.run_cli(*command)
            self.assertNotEqual(seen["code"], 0, seen)
            self.assertEqual(seen["https"].count("kscript-newest-v1"), 1, (command, seen))

    def test_a_program_that_loads_no_library_asks_nothing(self):
        (self.project / "plain.kscript").write_text("echo 1\n")
        (self.project / "plain.test.kscript").write_text('fn testOne() {\n    assert(1 == 1)\n}\n')
        for command in (["run", "plain.kscript"], ["check", "plain.kscript"], ["test", "plain.test.kscript"],
                        ["test", "plain.test.kscript", "--parallel"]):
            seen = self.run_cli(*command)
            self.assertEqual(seen["code"], 0, (command, seen))
            self.assertEqual((seen["https"], seen["http"]), ([], []), (command, seen))

    def test_offline_asks_nothing_and_names_lib_get(self):
        seen = self.run_cli("check", "main.kscript", "--offline")
        self.assertNotEqual(seen["code"], 0, seen)
        self.assertEqual((seen["https"], seen["http"]), ([], []), seen)
        self.assertIn("kscript lib get", seen["output"])

    def test_a_list_that_fails_its_check_stops_the_command(self):
        self.publish(self.stranger)
        for command in (["run", "main.kscript"], ["check", "main.kscript"]):
            seen = self.run_cli(*command)
            self.assertNotEqual(seen["code"], 0, seen)
            self.assertIn("KS_CATALOG", seen["output"])
            self.assertNotIn("package.kspkg", seen["https"], seen)


if __name__ == "__main__":
    unittest.main()
