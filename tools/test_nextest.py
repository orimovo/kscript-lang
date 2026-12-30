from hashlib import sha256
import os
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

from http.client import IncompleteRead
from io import BytesIO
from unittest.mock import call, patch
from urllib.error import HTTPError, URLError

import nextest
from nextest import download, install


class Install(unittest.TestCase):
    @patch("nextest.time.sleep")
    @patch("nextest.urllib.request.urlopen")
    def test_transient_gateway_error(self, fetch, sleep):
        fetch.side_effect = [HTTPError("url", 504, "timeout", {}, BytesIO()), BytesIO(b"archive")]
        self.assertEqual(download("url"), b"archive")
        self.assertEqual(fetch.call_count, 2)
        sleep.assert_called_once_with(2)

    @patch("nextest.time.sleep")
    @patch("nextest.urllib.request.urlopen")
    def test_download_failures_are_bounded(self, fetch, sleep):
        for code, count in ((404, 1), (403, 1), (500, 4), (502, 4), (503, 4)):
            fetch.reset_mock()
            fetch.side_effect = HTTPError("url", code, "error", {}, BytesIO())
            with self.assertRaises(HTTPError):
                download("url")
            self.assertEqual(fetch.call_count, count)

    @patch("nextest.time.sleep")
    @patch("nextest.urllib.request.urlopen")
    def test_a_server_that_fails_for_a_while_is_waited_for(self, fetch, sleep):
        class Cut(BytesIO):
            def read(self):
                raise IncompleteRead(b"par")

        fetch.side_effect = [HTTPError("url", 502, "bad gateway", {}, BytesIO()), Cut(), TimeoutError(), BytesIO(b"all")]
        self.assertEqual(download("url"), b"all")
        self.assertEqual(sleep.call_args_list, [call(2), call(5), call(15)])

    @patch("nextest.time.sleep")
    @patch("nextest.urllib.request.urlopen")
    def test_reset_or_timed_out_read_restarts_the_download(self, fetch, sleep):
        class Stalled(BytesIO):
            def read(self):
                raise TimeoutError("read timed out")

        partial = Stalled(b"partial")
        fetch.side_effect = [partial, URLError(ConnectionResetError()), BytesIO(b"complete")]
        self.assertEqual(download("url"), b"complete")
        self.assertTrue(partial.closed)
        self.assertEqual(sleep.call_count, 2)

    @patch("nextest.time.sleep")
    @patch("nextest.urllib.request.urlopen")
    def test_timeout_budget_and_permanent_url_errors(self, fetch, sleep):
        for error, attempts in [(TimeoutError(), 4), (URLError("unknown url type"), 1)]:
            fetch.reset_mock()
            fetch.side_effect = error
            with self.assertRaises(type(error)):
                download("url")
            self.assertEqual(fetch.call_count, attempts)
            self.assertLessEqual(sum(call.kwargs["timeout"] for call in fetch.call_args_list), 60)

    @patch("nextest.download")
    def test_cached_archive_verified_before_extraction(self, fetch):
        compressed = BytesIO()
        with tarfile.open(fileobj=compressed, mode="w:gz") as archive:
            member = tarfile.TarInfo("cargo-nextest.exe" if sys.platform == "win32" else "cargo-nextest")
            member.size = 4
            archive.addfile(member, BytesIO(b"tool"))
        fetch.return_value = compressed.getvalue()
        pin = ("test", sha256(fetch.return_value).hexdigest())
        with tempfile.TemporaryDirectory() as tmp, patch.dict(nextest.PINS, {sys.platform: pin}), \
                patch.dict(os.environ, RUNNER_TEMP=tmp, CARGO_HOME=tmp, KSCRIPT_TEST_DOWNLOADS="write"):
            nextest.main()
            os.environ["KSCRIPT_TEST_DOWNLOADS"] = "read"
            dest = Path(tmp) / "bin" / member.name
            dest.unlink()
            nextest.main()
            self.assertEqual(dest.read_bytes(), b"tool")
            fetch.assert_called_once()
            path = Path(tmp) / "kscript-test-downloads" / "nextest.tar.gz"
            path.write_bytes(b"changed")
            with self.assertRaisesRegex(SystemExit, "pinned digest"):
                nextest.main()
            self.assertEqual(dest.read_bytes(), b"tool")
            fetch.assert_called_once()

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
