"""Temporary Windows verification files must disappear even after a sharing violation."""
import unittest
from unittest.mock import patch

import dist


@patch("dist.time.sleep")
@patch("dist.tempfile.TemporaryDirectory")
class VerificationCleanup(unittest.TestCase):
    def setUp(self):
        self.busy = OSError("busy")
        self.busy.winerror = 32

    def test_cleanup_only(self, temp, sleep):
        folder = temp.return_value
        folder.name = "stage"
        folder.cleanup.side_effect = [self.busy, None]
        with self.assertRaisesRegex(ValueError, "invalid profile"):
            with dist.verification_directory():
                raise ValueError("invalid profile")
        self.assertEqual(folder.cleanup.call_count, 2)
        sleep.assert_called_once()

    def test_persistent_lock_fails(self, temp, sleep):
        temp.return_value.name = "stage"
        temp.return_value.cleanup.side_effect = self.busy
        with self.assertRaises(OSError), dist.verification_directory():
            pass
        self.assertEqual(sleep.call_count, 10)

    def test_other_errors_fail_immediately(self, temp, sleep):
        temp.return_value.name = "stage"
        temp.return_value.cleanup.side_effect = PermissionError()
        with self.assertRaises(PermissionError), dist.verification_directory():
            pass
        sleep.assert_not_called()
