import unittest

import run

ENVIRONMENT = {"revision": "0" * 40, "cpu": "c", "cpus": 1, "host": "h", "tools": {}}
ERROR = {"error": "boom"}


class Report(unittest.TestCase):
    def test_failed_rounds_are_published_beside_the_completed_ones(self):
        row = {"median_ms": 1.0, "p95_ms": 2.0}
        good = {"engines": ["go"], "samples": 1, "workloads": {"case": {"process": {"go": row}}}}
        load = {"startLoad": [1.0], "endLoad": [1.0]}
        report = {"label": "run", "environment": ENVIRONMENT, "matrix": ERROR,
                  "rounds": [load | {"processes": good, "application": {"failedTrials": [{"trial": 3}]}},
                             load | {"processes": ERROR, "application": ERROR}]}
        text = run.markdown(report)
        for part in ("round 2 processes", "round 2 application", "round 1 application trial 3", "| case |"):
            self.assertIn(part, text)


if __name__ == "__main__":
    unittest.main()
