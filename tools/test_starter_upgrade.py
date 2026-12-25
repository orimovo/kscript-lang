"""The parts of starter_upgrade.py that need no release and no build."""
import unittest

import starter_upgrade


class StarterUpgradeTest(unittest.TestCase):
    def test_the_last_release_is_the_highest_number(self):
        refs = "a\trefs/tags/v0.9.0\nb\trefs/tags/v0.16.0\nc\trefs/tags/v0.2.0\nd\trefs/tags/v1.0.0-rc.1\n"
        self.assertEqual(starter_upgrade.last_release(refs), "0.16.0")
        with self.assertRaises(ValueError):
            starter_upgrade.last_release("a\trefs/tags/fmt/v1.0.0\n")

    def test_the_archive_is_the_one_of_this_system(self):
        self.assertEqual(starter_upgrade.archive_name("Linux", "x86_64"), "kscript-linux-x64-dev.zip")
        self.assertEqual(starter_upgrade.archive_name("Darwin", "arm64"), "kscript-macos-arm64-dev.zip")
