"""The ecosystem runner classifies fake results; nothing here runs a compiler."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ecosystem as e  # noqa: E402


def case(file, name, passed=True, code=None):
    entry = {"file": file, "name": name, "passed": passed}
    if code:
        entry["diagnostic"] = {"code": code}
    return entry


def output(*cases):
    return json.dumps({"schemaVersion": 1, "result": {"cases": list(cases)}})


class Classify(unittest.TestCase):
    def test_first_code_is_the_earliest_in_either_form(self):
        self.assertEqual(e.first_code('x "code":"KS_TYPE" y KS_IMPORT'), "KS_TYPE")
        self.assertEqual(e.first_code("boom KS_LOCK later KS_TYPE"), "KS_LOCK")
        self.assertIsNone(e.first_code("plain failure"))
        self.assertIsNone(e.first_code(None))

    def test_subjects(self):
        self.assertEqual(e.describe("libraries/kscript-orm/tests/x.py"), ("kscript-orm", "package"))
        self.assertEqual(e.describe("providers/kscript-fly/tests/plans.py"), ("kscript-fly", "package"))
        self.assertEqual(e.describe("examples/calendar/check.py"), ("examples/calendar", "example"))
        self.assertEqual(e.describe("tests/web.py"), ("tests/web", "test"))

    def test_library_cases_group_by_package_and_kind(self):
        rows = e.library_results(output(
            case("libraries/kscript-a/src/a.test.kscript", "testOne"),
            case("libraries/kscript-a/src/index.kscript", "example:one", False, "KS_IMPORT"),
            case("libraries/kscript-a/src/index.kscript", "example:two", False, "KS_TYPE"),
            case("libraries/kscript-b/src/b.test.kscript", "testTwo", False)), 1)
        by = {(r["subject"], r["check"]): r for r in rows}
        self.assertEqual(len(rows), 3)
        failing = by[("kscript-a", "kscript test libraries: examples")]
        self.assertEqual((failing["status"], failing["code"], failing["detail"]),
                         (e.FAIL, "KS_IMPORT", "example:one"))
        self.assertEqual(by[("kscript-a", "kscript test libraries: unit tests")]["status"], e.PASS)
        self.assertIsNone(by[("kscript-b", "kscript test libraries: unit tests")]["code"])

    def test_unparseable_output_is_one_failure_with_its_code(self):
        rows = e.library_results("garbage KS_LOCK", 2)
        self.assertEqual([(r["status"], r["code"]) for r in rows], [(e.FAIL, "KS_LOCK")])
        self.assertEqual(e.library_results("", 0)[0]["status"], e.PASS)

    def test_failing_exit_without_failed_cases_still_fails(self):
        rows = e.library_results(output(case("libraries/kscript-a/a.kscript", "t")), 3)
        self.assertEqual(sum(r["status"] == e.FAIL for r in rows), 1)


class Runs(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.context = {"libraries": str(self.root), "kscript": "kscript", "timeout": 5}

    def put(self, path):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text("", encoding="utf-8")

    def fake(self, code=0, out="", err=""):
        calls = []

        def run(command, **kwargs):
            calls.append((command, kwargs))
            return SimpleNamespace(returncode=code, stdout=out, stderr=err)
        run.calls = calls
        return run

    def test_pass_fail_and_code(self):
        self.put("tests/web.py")
        item = e.script("tests/web.py")
        ok, _ = e.run_script(item, self.context, self.fake(0))
        bad, text = e.run_script(item, self.context, self.fake(1, err="KS_LOCK here"))
        self.assertEqual((ok["status"], ok["code"]), (e.PASS, None))
        self.assertEqual((bad["status"], bad["code"]), (e.FAIL, "KS_LOCK"))
        self.assertIn("KS_LOCK", text)

    def test_missing_script_fails_and_missing_service_skips(self):
        self.assertEqual(e.run_script(e.script("tests/gone.py"), self.context, self.fake())[0]["status"], e.FAIL)
        self.put("tests/mail.py")
        item = e.script("tests/mail.py", e.SERVICE, needs=e.SERVICE_NEED)
        run = self.fake()
        self.assertEqual(e.run_script(item, self.context, run)[0]["status"], e.SKIP)
        self.assertEqual(run.calls, [])
        self.assertEqual(e.run_script(item, self.context | {"service": "svc"}, run)[0]["status"], e.PASS)

    def test_postgres_is_scoped_to_the_items_that_need_it(self):
        self.put("tests/storage.py")
        self.put("tests/web.py")
        context = self.context | {"service": "svc", "postgres": "postgresql://private"}
        needs = e.script("tests/storage.py", e.SERVICE, needs=e.POSTGRES_NEED)
        run = self.fake()
        e.run_script(needs, context, run)
        e.run_script(e.script("tests/web.py"), context, run)
        self.assertIn("KSCRIPT_TEST_POSTGRES", run.calls[0][1]["env"])
        self.assertNotIn("KSCRIPT_TEST_POSTGRES", run.calls[1][1]["env"])
        self.assertEqual(e.run_script(needs, self.context | {"service": "svc"}, run)[0]["status"], e.SKIP)

    def test_timeout_is_a_failure(self):
        self.put("tests/web.py")

        def run(command, **kwargs):
            raise subprocess.TimeoutExpired(command, 1, output="KS_TYPE")
        row, _ = e.run_script(e.script("tests/web.py"), self.context, run)
        self.assertEqual((row["status"], row["detail"]), (e.FAIL, e.TIMEOUT))

    def test_every_item_runs_after_failures(self):
        for item in e.SCRIPTS:
            self.put(item["path"])
        run = self.fake(1, out="", err="KS_TYPE")
        rows = e.run_all(self.context | {"service": "svc", "postgres": "pg"}, run)
        ran = [c[0] for c in run.calls]
        self.assertEqual(len(ran), len(e.SCRIPTS) + 1)
        self.assertEqual(len(e.broken(rows)), len(e.SCRIPTS) + 1)

    def test_no_argument_checks_get_no_compiler_path(self):
        self.put("tests/builds.py")
        run = self.fake()
        e.run_script(e.bare("tests/builds.py"), self.context, run)
        self.assertEqual(len(run.calls[0][0]), 3)


class Reports(unittest.TestCase):
    ROWS = [e.result("kscript-a", "package", "x", e.FAIL, "KS_TYPE", "boom"),
            e.result("kscript-a", "package", "y", e.FAIL, None, "exit 1"),
            e.result("tests/web", "test", "z", e.PASS),
            e.result("tests/mail", "test", "w", e.SKIP, detail=e.MISSING)]

    def test_counts_and_broken(self):
        self.assertEqual(e.counts(self.ROWS), {e.PASS: 1, e.FAIL: 2, e.SKIP: 1})
        self.assertEqual(len(e.broken(self.ROWS)), 2)

    def test_markdown_lists_only_broken_rows_in_the_table(self):
        report = e.markdown(self.ROWS, {"compiler": "abc"})
        table = [line for line in report.splitlines() if line.startswith("|")]
        self.assertEqual(len(table), 2 + 2)  # header, rule, two broken rows
        self.assertIn("KS_TYPE", report)
        self.assertNotIn("| tests/web ", report)

    def test_cells_cannot_break_the_table(self):
        self.assertNotIn("\n", e.cell("a|b\nc"))
        self.assertNotIn("|", e.cell("a|b").replace("\\|", ""))

    def test_one_annotation_per_broken_subject(self):
        self.assertEqual(len(e.annotations(self.ROWS)), 1)

    def test_unlisted_scripts_are_found(self):
        text = 'python3 -B tests/web.py "$cli"\npython3 -B tests/brand_new.py "$cli"\n' \
               'python3 -B "providers/kscript-$package/tests/check.py"\n'
        self.assertEqual(e.unlisted(text), ["tests/brand_new.py"])

    def test_script_paths_are_unique(self):
        paths = [(i["path"], i["args"]) for i in e.SCRIPTS]
        self.assertEqual(len(paths), len(set(paths)))


if __name__ == "__main__":
    unittest.main()
