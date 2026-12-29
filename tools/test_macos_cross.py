import os
import subprocess
import tempfile
import unittest
from pathlib import Path

import macos_cross


class MacosCross(unittest.TestCase):
    def test_both_mac_suites_receive_the_same_two_builds(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        ci = (workflows / "ci-package-macos.yml").read_text()
        caller = (workflows / "ci.yml").read_text().split("\n  package-apple-silicon:\n")[1].split("\n\n")[0]
        build, tests = ci.split("\n  macos-binaries:\n")[1].split("\n  package-macos:\n")
        self.assertIn("profile: [prod, dev]", build)
        self.assertIn("name: macos-binaries-${{ matrix.profile }}", build)
        self.assertIn("needs: platforms", caller)
        self.assertNotIn("needs:", tests)
        self.assertIn("if: contains(fromJSON(needs.platforms.outputs.os), 'macos-15')", caller)
        self.assertIn("macos-binaries (prod)\n            macos-binaries (dev)", tests)
        self.assertIn("if: inputs.restore", build)
        self.assertIn("steps.cross.outputs.hit != 'true'", build)
        self.assertIn("if: matrix.profile == 'dev' && inputs.candidate != ''", build)
        self.assertIn("CARGO_PROFILE_RELEASE_LTO: 'fat'", build)
        self.assertIn("suite: [install, attacks]", tests)
        self.assertIn("attacks.py macos/dev/kscript --production macos/prod/kscript --parallel-targets", tests)
        for profile in ("prod", "dev"):
            self.assertIn(f"name: macos-binaries-{profile}\n          path: macos/{profile}", tests)
        for job in (build, tests):
            self.assertIn("fail-fast: false", job)
        for script in ("preview.py", "dist.py --bin-dir macos/prod", "dist.py --bin-dir macos/dev",
                       "smoke.py", "guide.py", "uninstall.py", "attacks.py"):
            step = tests.split(script)[0].rsplit("- name:", 1)[1]
            suite = "attacks" if script == "attacks.py" else "install"
            self.assertEqual(tests.count(script), 1)
            self.assertIn(f"if: matrix.suite == '{suite}'", step)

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
