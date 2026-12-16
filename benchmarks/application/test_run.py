"""Regression tests for an incomplete or altered HTTP comparison."""
import json
import unittest

import run


class Reports(unittest.TestCase):
    def setUp(self):
        self.report = json.loads((run.HERE / "report-a.json").read_text())
        self.samples = self.report["runs"][0]["after-app"]["samples"]

    def test_missing_trial(self):
        self.report["runs"].pop()
        with self.assertRaises(ValueError):
            run.verify(self.report)

    def test_partial_batch(self):
        self.samples[0]["latencyNs"].pop()
        with self.assertRaises(ValueError):
            run.verify(self.report)

    def test_failure(self):
        self.samples[0]["errors"] = ["timeout"]
        with self.assertRaises(ValueError):
            run.verify(self.report)

    def test_recomputed_summary(self):
        self.samples[0]["wallNs"] += 1_000_000_000
        with self.assertRaises(ValueError):
            run.verify(self.report)

    def test_protocol(self):
        self.report["protocol"]["probes"]["after-vm"][0]["status"] = 200
        with self.assertRaises(ValueError):
            run.verify(self.report)

    def test_peer_and_template_equivalence(self):
        checks, go = run.cases("go")
        self.assertEqual(run.cases("php")[0], checks)
        _, ks = run.cases("after-vm")
        template = ks.pop("template")
        self.assertEqual(ks, go)
        for page, fixed in zip(template, go["html"], strict=True):
            page["request"] = page["request"].replace("/issues-template", "/issues")
            self.assertEqual(page, fixed)


if __name__ == "__main__":
    unittest.main()
