import os
import subprocess
import tempfile
import unittest
from pathlib import Path

import macos_cross


class MacosCross(unittest.TestCase):
    def test_an_unpinned_archive_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                macos_cross.unpack(b"other", Path(tmp))
            self.assertEqual(list(Path(tmp).iterdir()), [])

    @unittest.skipIf(os.name == "nt", "a POSIX linker script")
    def test_the_linker_replaces_apple_only_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            linker = macos_cross.write(root)
            zig = root / "ziglang/zig"
            zig.parent.mkdir()
            zig.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
            zig.chmod(0o755)
            out = subprocess.check_output(
                [linker, "a.o", "-arch", "arm64", "-isysroot", "/sdk", "-mmacosx-version-min=11.0.0", "-lobjc",
                 "-o", "app"], text=True).split()
            self.assertEqual(out, ["cc", "-target", macos_cross.ZIG_TARGET, f"-L{root}/lib", f"-F{root}",
                                   "a.o", "-lobjc", "-o", "app"])
            for name in macos_cross.STUBS:
                self.assertTrue((root / name).is_file())


if __name__ == "__main__":
    unittest.main()
