import os
import tempfile
import unittest
from pathlib import Path

from nextest import install


class Install(unittest.TestCase):
    def test_writes_when_missing_or_different(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "cargo-nextest"
            self.assertTrue(install(b"v1", dest))
            self.assertEqual(dest.read_bytes(), b"v1")
            self.assertTrue(install(b"v2", dest))
            self.assertEqual(dest.read_bytes(), b"v2")
            self.assertEqual([p.name for p in Path(tmp).iterdir()], ["cargo-nextest"])

    @unittest.skipIf(os.name == "nt" or os.geteuid() == 0, "needs a directory it cannot write")
    def test_leaves_an_identical_binary_alone(self):
        # Stands in for a binary another job is running: it cannot be
        # rewritten, so installing the same bytes must not try.
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "cargo-nextest"
            install(b"pinned", dest)
            os.chmod(tmp, 0o555)
            try:
                self.assertFalse(install(b"pinned", dest))
                with self.assertRaises(PermissionError):
                    install(b"other", dest)
            finally:
                os.chmod(tmp, 0o755)


if __name__ == "__main__":
    unittest.main()
