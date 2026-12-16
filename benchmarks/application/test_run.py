"""Regression tests for an incomplete or altered HTTP comparison."""
import json
import unittest
from unittest.mock import patch

import run


class Reports(unittest.TestCase):
    def setUp(self):
        self.report = json.loads((run.HERE / "report-a.json").read_text())
        # Test validation of fresh runs independently of the archive digest.
        self.report["protocol"] = run.protocol()
        self.samples = self.report["runs"][0]["after-app"]["samples"]

    def test_current_and_archived_reports(self):
        run.verify(self.report)
        for name in ("report-a", "report-b", "report-integrated-a", "report-integrated-b"):
            with self.subTest(name=name):
                archived = json.loads((run.HERE / (name + ".json")).read_text())
                run.verify(archived)
                archived["meta"]["cpu"] = "changed"
                with self.assertRaisesRegex(ValueError, "unrecognized report"):
                    run.verify(archived)

    def test_archive_still_checks_live_workload(self):
        archived = json.loads((run.HERE / "report-a.json").read_text())
        changed = run.sources()
        changed["issues.kscript"]["sha256"] = "0" * 64
        with patch.object(run, "sources", return_value=changed):
            with self.assertRaisesRegex(ValueError, "source, protocol or result mismatch"):
                run.verify(archived)

    def test_current_runner_cannot_reuse_pre_migration_handler(self):
        archived = json.loads((run.HERE / "report-a.json").read_text())
        self.report["protocol"]["sources"]["issues.kscript"] = archived["protocol"]["sources"]["issues.kscript"]
        with self.assertRaisesRegex(ValueError, "source, protocol or result mismatch"):
            run.verify(self.report)

    def test_unknown_runner_and_changed_source(self):
        for name in ("run.py", "client.go"):
            with self.subTest(name=name):
                self.report["protocol"] = run.protocol()
                self.report["protocol"]["sources"][name]["sha256"] = "0" * 64
                with self.assertRaises(ValueError):
                    run.verify(self.report)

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
