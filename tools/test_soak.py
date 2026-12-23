import unittest

import soak

QUICK = [0.01] * 25


class SlowAfter(unittest.TestCase):
    def late(self, *times):
        return QUICK[len(times):] + list(times)

    def test_a_paused_runner_is_not_a_slow_service(self):
        self.assertFalse(soak.slow_after([]))
        self.assertFalse(soak.slow_after([QUICK] * 12))
        self.assertFalse(soak.slow_after([QUICK] * 11 + [self.late(1.2, 3)]))

    def test_a_slow_service_is(self):
        self.assertTrue(soak.slow_after([QUICK] * 11 + [self.late(1.1, 1.1, 1.1)]))
        self.assertTrue(soak.slow_after([QUICK] * 8 + [self.late(1.1)] * 4))
        self.assertTrue(soak.slow_after([QUICK] * 11 + [self.late(soak.BUSY + 1)]))


if __name__ == "__main__":
    unittest.main()
