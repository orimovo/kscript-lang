"""Regression checks for the native service's cross-revision Preflight key."""
from pathlib import Path
import tempfile
import unittest

from service_inputs import stage


class ServiceInputs(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "libraries"
        self.service = self.root / "services"
        self.service.mkdir(parents=True)
        (self.service / "Cargo.toml").write_text('[package]\nname="kscript-services"\n')
        (self.service / "Cargo.lock").write_text('[[package]]\nname="kscript-services"\n')
        self.lua = self.service / "redis.lua"
        self.lua.write_text("return 1")
        self.dest = self.root.parent / "staged"

    def test_only_the_compiled_tree_is_shared(self):
        key = stage(self.root, self.dest)
        self.assertTrue(key)
        (self.root / "example.kscript").write_text("echo 1")
        other = self.root.parent / "other"
        self.assertEqual(stage(self.root, other), key)
        self.assertFalse((other / "example.kscript").exists())
        for name in ("redis.lua", "Cargo.lock", "Cargo.toml"):
            file = self.service / name
            original = file.read_text()
            file.write_text(original + "\n")
            self.assertNotEqual(stage(self.root, self.root.parent / name), key)
            file.write_text(original)

    def test_unknown_inputs_keep_the_commit_key(self):
        for name in ("Cargo.toml", ".cargo", "services/build.rs", "services/.cargo"):
            file = self.root / name
            file.touch()
            self.assertIsNone(stage(self.root, self.dest))
            file.unlink()
        link = self.service / "link"
        link.symlink_to("../outside")
        self.assertIsNone(stage(self.root, self.dest))
        link.unlink()
        with (self.service / "Cargo.lock").open("a") as lock:
            lock.write('[[package]]\nname="external-path-dependency"\n')
        self.assertIsNone(stage(self.root, self.dest))
        self.assertFalse(self.dest.exists())
