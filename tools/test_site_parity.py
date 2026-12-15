from contextlib import redirect_stderr, redirect_stdout
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import site_parity


OK = subprocess.CompletedProcess([], 0, b'{"schemaVersion":1,"result":{"diagnostics":[]}}', b'')
REJECT = subprocess.CompletedProcess(
    [], 3, b'{"schemaVersion":1,"diagnostics":[{"code":"KS_TYPE","message":"private"}]}', b'',
)


class SiteParityTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        base = Path(temp.name).resolve()
        self.cli = base / "cli"
        self.cli.touch()
        self.root = base / "private"
        self.root.mkdir()
        self.script = self.root / "private.kscript"
        self.script.write_text('echo "private"')
        runner = patch("site_parity.subprocess.run", return_value=OK)
        self.run_cli = runner.start()
        self.addCleanup(runner.stop)

    def check(self, status):
        stream = io.StringIO()
        with redirect_stdout(stream):
            code = site_parity.main(["--kscript", str(self.cli), str(self.root)])
        self.assertEqual(code, status)
        self.assertNotIn("private", stream.getvalue())
        self.assertNotIn(str(self.root.parent), stream.getvalue())
        return json.loads(stream.getvalue())

    def test_clean_static_check_is_not_behavioural_evidence(self):
        (self.root / "static.html").write_text("<p>info@example.com</p>")
        (self.root / "data.json").write_text("@sign_in()")
        report = self.check(0)
        self.assertEqual(report["behaviourParity"], "unverified")
        self.assertEqual(report["accepted"], 1)
        self.assertEqual(report["legacyViews"], 0)
        self.run_cli.assert_called_once_with(
            [self.cli, "check", self.script, "--json"], cwd=self.cli.parent,
            env={}, stdin=subprocess.DEVNULL, capture_output=True, timeout=15,
        )

    def test_rejections_are_counted_without_echoing_diagnostics(self):
        nested = self.root / "nested"
        nested.mkdir()
        (nested / "second.kscript").write_text("$old")
        self.run_cli.side_effect = [REJECT, OK]
        report = self.check(1)
        self.assertEqual((report["scripts"], report["accepted"], report["rejected"]), (2, 1, 1))

    def test_marked_views_block_independently_of_static_html(self):
        (self.root / "page.html").write_text("<p>@display($item)</p>")
        (self.root / "data.xml").write_text("<thing/>")
        (self.root / "legacy.ks.xml").write_text("<view/>")
        report = self.check(1)
        self.assertEqual((report["views"], report["legacyViews"]), (2, 2))
        self.assertEqual(self.run_cli.call_count, 1)

    def test_service_review_counts_files_per_family(self):
        self.script.write_text("@sign_in() @sign_in() @query() @queue()")
        hints = self.check(1)["serviceHints"]
        self.assertEqual((hints["identity"], hints["database"], hints["jobs"]), (1, 1, 1))

    def test_empty_and_invalid_inputs_are_incomplete(self):
        self.script.write_bytes(b"\xff")
        self.check(2)
        self.script.unlink()
        self.check(2)
        self.run_cli.assert_not_called()

    def test_checker_failures_are_not_source_rejections(self):
        for result in (
            subprocess.CompletedProcess([], 0, b"private", b""),
            subprocess.CompletedProcess([], 0, OK.stdout, b"private"),
            subprocess.CompletedProcess([], 3, OK.stdout, b""),
            subprocess.CompletedProcess([], 2, REJECT.stdout, b""),
            subprocess.TimeoutExpired("private", 15),
            OSError("private"),
        ):
            self.run_cli.side_effect = [result]
            self.check(2)

    def test_argument_errors_are_redacted(self):
        stream = io.StringIO()
        with redirect_stderr(stream), self.assertRaises(SystemExit) as error:
            site_parity.main(["--kscript", str(self.cli), str(self.root), "private"])
        self.assertEqual(error.exception.code, 2)
        self.assertNotIn("private", stream.getvalue())

    def test_cli_inside_site_cannot_be_selected(self):
        self.cli = self.root / "private"
        self.cli.touch()
        self.check(2)
        self.run_cli.assert_not_called()

    def test_link_anywhere_blocks_before_any_check(self):
        link = self.root / "linked"
        try:
            link.symlink_to(self.cli)
        except OSError:
            self.skipTest("No symlink permission")
        self.check(2)
        link.unlink()
        parent = self.root.parent / "alias"
        parent.symlink_to(self.root.parent, target_is_directory=True)
        self.root = parent / self.root.name
        self.check(2)
        self.run_cli.assert_not_called()


if __name__ == "__main__":
    unittest.main()
