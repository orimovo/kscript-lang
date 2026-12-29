"""Cross-repository compiler exchange must match the actual release build."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import cost_exchange as c


class CostExchange(unittest.TestCase):
    def test_identity(self):
        env = dict(ImageVersion="20261212", RUNNER_OS="Linux", RUNNER_ARCH="X64",
                   ImageOS="ubuntu24", KSCRIPT_FAST_TARGET=c.TARGET)
        with patch.dict(os.environ, env, clear=True), patch.object(c, "output", return_value=b"1"):
            expected = c.identity("a"*40)
            self.assertNotEqual(expected, c.identity("b"*40))
            for key in ("RUSTFLAGS", "CARGO_PROFILE_RELEASE_LTO", "ImageVersion", "CC", "SDKROOT",
                        "KSCRIPT_CATALOGUE_PUBLIC_KEY"):
                with patch.dict(os.environ, {key:"other"}):
                    self.assertNotEqual(expected, c.identity("a"*40))
            with patch.object(c, "output", return_value=b"2"):
                self.assertNotEqual(expected, c.identity("a"*40))
            del os.environ["ImageVersion"]
            with self.assertRaises(ValueError):
                c.identity("a"*40)

    def test_bundle_has_only_requested_executables(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive = root / "cost.tar"
            for name in (*c.NAMES, "other"):
                path = root / name
                path.write_bytes(b"test")
                path.chmod(0o755)
            c.package(root, archive)
            import tarfile
            with tarfile.open(archive) as tar:
                self.assertCountEqual(tar.getnames(), c.NAMES)
            (root / "kscript").unlink()
            with self.assertRaises(ValueError):
                c.package(root, root / "second.tar")

    def test_capture_before_profiling(self):
        workflow = (Path(__file__).parents[1] / ".github/workflows/competition.yml").read_text()
        start = workflow.index("  growth:")
        self.assertLess(workflow.index(c.RECIPE, start), workflow.index("tools/cost_exchange.py", start))
        self.assertLess(workflow.index("orimovo/scurry/exchange@", start), workflow.index("tools/growth.py"))
