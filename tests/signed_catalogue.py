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

    def release(self, folder, tag, publisher=None, catalogue=None):
        """A catalogue release in a folder, as `kscript update` and setup keep it."""
        folder.mkdir(parents=True, exist_ok=True)
        catalogue = self.catalogue if catalogue is None else catalogue
        editor = (ROOT / "target" / EDITOR).read_bytes()
        program = f"services of {tag}".encode()
        files = {CATALOG: catalogue, EDITOR: editor, dist.services_asset(): program}
        index = dict(schemaVersion=1, registry=REGISTRY, channel="prerelease", tag=tag,
                     sha256={name: sha256(data).hexdigest() for name, data in files.items()})
        (folder / CATALOG).write_bytes(catalogue)
        (folder / EDITOR).write_bytes(editor)
        (folder / dist.SERVICES).write_bytes(program)
        (folder / INDEX).write_text(json.dumps(index, separators=(",", ":")))
        (publisher or self.publisher).sign(folder / INDEX)

    def installation(self):
        """A managed installation whose bin folder has catalog/900.1."""
        root = Path(tempfile.mkdtemp(dir=self.root))
        self.bin = root / "bin"
        self.bin.mkdir()
        os.link(self.cli, self.bin / "kscript")
        self.release(self.bin, "catalog/900.1")
        (self.bin / ".kscript-install").write_text(f"{dist.VERSION}\n")
        return root / "libraries" / dist.VERSION

    def tag(self):
        result = self.run_cli("--verify-libraries")
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.strip(), result.stderr

    def test_an_installation_reads_the_newest_set_and_says_when_it_is_damaged(self):
        sets = self.installation()
        self.release(sets / "901.1", "catalog/901.1")
        self.release(sets / "902.1", "catalog/902.1", publisher=self.stranger)
        tag, said = self.tag()
        self.assertEqual(tag, "catalog/901.1")
        self.assertIn("the libraries of catalog/902.1 are damaged. Using catalog/901.1", said)
        (sets / "901.1" / EDITOR).write_bytes(b"changed")
        tag, said = self.tag()
        self.assertEqual(tag, "catalog/900.1")
        self.assertIn("catalog/902.1, catalog/901.1 are damaged", said)

    def test_setup_keeps_a_newer_set_that_kscript_update_fetched(self):
        self.publish(self.publisher, tag=load_pin()["tag"])
        setup = self.bin / "setup"
        with mock.patch.multiple(dist, INDEX=self.bin / INDEX, SIGNATURE=self.bin / SIGNATURE):
            dist.setup(self.root, setup, production=False)

        def run(home, *args):
            done = subprocess.run([setup, "--root", home, "--no-modify-path", *args], capture_output=True,
                                  text=True, timeout=60)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            index = json.loads((home / "bin" / INDEX).read_text())
            return index["tag"], done.stdout

        changed = json.loads(self.catalogue)
        changed["files"]["kscript-http/src/index.kscript"] = "export fn x(): int => 1\n"
        newer, unknown = "catalog/999999.1", "catalog/999999.2"
        for old in (None, "0.0.1"):
            with self.subTest(upgrade_from=old):
                home = Path(tempfile.mkdtemp(dir=self.root))
                run(home)
                if old:
                    (home / "bin/.kscript-install").write_text(f"{old}\n")
                sets = home / "libraries" / (old or dist.VERSION)
                self.release(sets / "999999.1", newer)
                self.release(sets / "999999.2", unknown, catalogue=json.dumps(changed).encode())
                tag, said = run(home, *(["--upgrade-from", old, dist.VERSION, "dev"] if old else []))
                self.assertEqual(tag, newer)
                self.assertIn(f"Not keeping {unknown}", said)
                self.assertIn(f"Keeping {newer}", said)
                self.assertEqual((home / "bin" / dist.SERVICES).read_bytes(), f"services of {newer}".encode())

    def test_a_catalogue_named_by_the_environment_is_checked_too(self):
        other = self.bin / "other"
        other.mkdir()
        shutil.move(self.bin / CATALOG, other / CATALOG)
        self.refused(KSCRIPT_CATALOG=str(other / CATALOG))


if __name__ == "__main__":
    unittest.main()
