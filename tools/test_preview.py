import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import preview


class PreviewTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.binary = self.root / preview.CLI
        self.binary.write_bytes(b"local build")
        binary = patch.object(preview, "BINARY", self.binary)
        binary.start()
        self.addCleanup(binary.stop)
        self.output = self.root / "preview"
        self.archive = self.output / preview.ARCHIVE
        self.checksum = self.output / preview.CHECKSUM
        preview.build(self.output)

    def test_repeatable_packaging_and_no_overwrite(self):
        original = self.archive.read_bytes()
        os.utime(self.binary, (1000000000, 1000000000))
        second = self.root / "second"
        preview.build(second)
        self.assertEqual((second / preview.ARCHIVE).read_bytes(), original)
        self.assertEqual((second / preview.CHECKSUM).read_bytes(), self.checksum.read_bytes())
        with ZipFile(self.archive) as archive:
            self.assertEqual(archive.namelist(), [preview.CLI, "email.kscript"])
            self.assertEqual(archive.getinfo(preview.CLI).external_attr >> 16, 0o100755)
        with self.assertRaises(FileExistsError):
            preview.build(self.output)

    def assert_rejected(self):
        with (patch("sys.argv", ["preview", "--verify", str(self.output)]),
              patch.object(preview, "smoke") as smoke,
              self.assertRaises(ValueError)):
            preview.main()
        smoke.assert_not_called()

    def test_corruption_and_wrong_checksum(self):
        original = self.archive.read_bytes()
        self.archive.write_bytes(original[:-1])
        self.assert_rejected()
        self.archive.write_bytes(original)
        self.checksum.write_bytes(b"wrong")
        self.assert_rejected()

    def test_unexpected_files_even_with_updated_checksum(self):
        extra = self.output / "extra"
        extra.touch()
        self.assert_rejected()
        extra.unlink()
        with ZipFile(self.archive, "a") as archive:
            archive.writestr("../extra", b"unexpected")
        self.checksum.write_bytes(preview.checksum(self.archive.read_bytes()))
        self.assert_rejected()
        self.assertFalse((self.root / "extra").exists())

    def test_wrong_local_build(self):
        self.binary.write_bytes(b"different build")
        self.assert_rejected()

    def test_smoke_uses_verified_bytes_and_checks_output(self):
        data = preview.verify(self.output)
        self.binary.write_bytes(b"changed after verification")
        output = b'{"schemaVersion":1,"result":{"output":"example.com"}}'
        context = b'{"result":{"environment":"prod","commands":["mcp"],"toolLibraries":{"kscript/mcp":{"linked":false},"kscript/fmt":{"dispatch":false}}}}'

        def execute(command, cwd, **options):
            self.assertEqual(options["env"]["KSCRIPT_ENV"], "prod")
            if command == [cwd / preview.CLI, "context"]:
                return subprocess.CompletedProcess(command, 0, stdout=context, stderr=b"")
            self.assertEqual(command, [cwd / preview.CLI, "run", "email.kscript"])
            self.assertEqual(command[0].read_bytes(), b"local build")
            self.assertEqual((cwd / "email.kscript").read_bytes(), preview.EXAMPLE.read_bytes())
            self.assertTrue(options["check"])
            return subprocess.CompletedProcess(command, 0, stdout=output, stderr=b"")

        with patch.object(preview.subprocess, "run", side_effect=execute) as run:
            preview.smoke(data)
            self.assertFalse(run.call_args.kwargs["cwd"].exists())
            output = b'{"schemaVersion":1,"result":{"output":"wrong"}}'
            with self.assertRaisesRegex(ValueError, "smoke result"):
                preview.smoke(data)
            baseline = context
            for field in (b'"linked":', b'"dispatch":'):
                context = baseline.replace(field + b"false", field + b"true")
                with self.assertRaisesRegex(ValueError, "exclude the MCP"):
                    preview.smoke(data)
