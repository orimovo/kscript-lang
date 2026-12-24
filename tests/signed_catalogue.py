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


if __name__ == "__main__":
    unittest.main()
