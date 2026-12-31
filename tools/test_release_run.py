import unittest
from unittest import mock

import dist
import release_run


class Script(unittest.TestCase):
    def test_a_candidate_checkout_asks_the_script_for_the_candidate(self):
        for windows, flag in ((False, "--rc"), (True, "-Rc")):
            for version, asked in (("0.24.0-rc.1", True), ("0.24.0", False)):
                with self.subTest(windows=windows, version=version), \
                        mock.patch.object(dist, "VERSION", version), \
                        mock.patch.object(release_run, "WINDOWS", windows):
                    self.assertEqual(flag in release_run.script("root"), asked)


if __name__ == "__main__":
    unittest.main()
