import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import samples


class Samples(unittest.TestCase):
    def test_money_is_translated_in_what_csharp_printed_only(self):
        self.assertEqual(samples.expected("GBP -4.50 and GBP 12.00"), "-GBP4.50 and GBP12.00")
        self.assertEqual(samples.normalised("GBP 12.00 in 3 ms"), "GBP 12.00 in <time>")

    def test_a_difference_says_what_it_is(self):
        item = {"id": "X", "kind": "on purpose", "what": "differs", "decision": "", "files": ["a::one"]}
        with self.assertRaises(ValueError):
            samples.gaps([item])
        item["decision"] = "02-021"
        self.assertEqual(samples.gaps([item])["a"][0]["case"], "one")

    def test_a_budget_is_divided_to_see_that_it_is_not_loose(self):
        self.assertEqual(samples.tightened("test.within(steps: 1000, run: fn() {"), "test.within(steps: 400, run: fn() {")

    def test_a_gapped_test_says_how_it_fails(self):
        item = {"id": "X", "kind": "gap", "what": "w", "files": ["samples/a.test.kscript::One"]}
        with self.assertRaises(ValueError):
            samples.gaps([item])
        how = {"code": "KS_ASSERT", "value": "2"}
        listed = samples.gaps([dict(item, fails={"samples/a.test.kscript::One": how})])
        self.assertEqual(listed["samples/a.test.kscript"][0]["fails"], how)
        samples.gaps([dict(item, past="set-in-method")])

    def test_a_decision_can_record_how_a_test_fails(self):
        entry = "samples/a.test.kscript::One"
        how = {"code": "KS_ASSERT", "value": "2"}
        item = {"id": "X", "kind": "on purpose", "what": "w", "decision": "02-021", "files": [entry],
                "fails": {entry: how}}
        known = samples.gaps([item])["samples/a.test.kscript"]
        self.assertEqual(samples.gapped(known), {"One": None})
        self.assertEqual(known[0]["fails"], how)
        del item["fails"]
        self.assertEqual(samples.gapped(samples.gaps([item])["samples/a.test.kscript"]), {})

    def test_a_gap_of_a_program_cannot_accept_any_output(self):
        item = {"id": "X", "kind": "gap", "what": "w", "files": ["samples/a/main.kscript"]}
        with self.assertRaises(ValueError):
            samples.gaps([item])
        with mock.patch.dict(samples.PAST, {"known": str}):
            samples.gaps([dict(item, past="known")])

    def test_a_batch_adds_files_to_a_difference_it_does_not_define(self):
        with tempfile.TemporaryDirectory() as folder:
            one = {"differences": [{"id": "X", "kind": "gap", "what": "w", "files": ["a"]}]}
            Path(folder, "1.json").write_text(json.dumps(one))
            Path(folder, "2.json").write_text(json.dumps({"differences": [{"id": "X", "files": ["b"]}]}))
            self.assertEqual(samples.differences_of(Path(folder))[0]["files"], ["a", "b"])
            Path(folder, "3.json").write_text(json.dumps(one))
            with self.assertRaises(ValueError):
                samples.differences_of(Path(folder))

    def test_checks_in_text_and_comments_do_not_count(self):
        written = "assert(a) // assert(b)\nlet t = 'assert(c)'\ntest.fails(f, 'Type')\n"
        self.assertEqual(samples.checks(samples.NATIVE_CHECKS, _Text(written)), 2)


class Printed(unittest.TestCase):
    def test_the_inventory_is_printed_and_the_check_says_nothing(self):
        for words, printed in ((["inventory"], True), (["inventory", "--check"], False)):
            with contextlib.redirect_stdout(io.TextIOWrapper(io.BytesIO(), encoding="utf-8")) as out:
                self.assertEqual(samples.main(words), 0)
                out.flush()
                text = out.buffer.getvalue().decode()
            self.assertEqual(text.startswith("# The C# samples on native\n"), printed)
            self.assertEqual(text == "", not printed)


class Refused(unittest.TestCase):
    """A file that C# refuses is refused at the same place, once."""

    error = {"file": "samples/a.kscript", "code": "KS5012", "line": 4, "column": 15, "at": "abc"}

    def native(self, **changed):
        return dict(self.error, code="KS_TYPE", column=9, **changed)

    def recorded(self, errors):
        return [{name: error[name] for name in ("file", "code", "line", "column")} for error in errors]

    def problems(self, ours, theirs=None, known=()):
        theirs = [self.error] if theirs is None else theirs
        return samples.refusal_problems(theirs, ours, self.recorded(ours), list(known))

    def test_the_same_place_passes_whatever_the_code_and_column(self):
        self.assertEqual(self.problems([self.native()]), [])

    def test_a_wrong_line_or_word_fails(self):
        self.assertTrue(self.problems([self.native(line=5)]))
        self.assertTrue(self.problems([self.native(at="n")]))

    def test_a_second_error_fails(self):
        self.assertTrue(self.problems([self.native(), self.native(line=6)]))

    def test_an_accepted_mistake_and_a_refused_sound_file_fail(self):
        self.assertTrue(self.problems([]))
        self.assertTrue(self.problems([self.native()], theirs=[]))

    def test_another_code_than_the_recorded_one_fails(self):
        ours = [self.native()]
        self.assertTrue(samples.refusal_problems([self.error], ours, [dict(self.recorded(ours)[0], code="KS_NAME")], []))

    def test_a_listed_difference_allows_only_what_is_recorded(self):
        gap = {"id": "X", "kind": "gap"}
        self.assertEqual(self.problems([], known=[gap]), [])
        self.assertTrue(samples.refusal_problems([self.error], [self.native(line=9)], [], [gap]))
        self.assertTrue(self.problems([self.native()], known=[gap]))


class Added(unittest.TestCase):
    def test_an_added_file_is_there_says_why_and_passes_check(self):
        with tempfile.TemporaryDirectory() as folder:
            work = Path(folder).resolve() / "samples"
            work.mkdir()
            (work / "a.kscript").write_text("")
            # `false` stands in for a check that refuses.
            found = samples.added_problems("false", work, {"samples/a.kscript": " ", "samples/b.kscript": "w"}, {})
        self.assertEqual([problem.split(": ")[1].split(" file")[0] for problem in found],
                         ["added without saying why", "an added", "listed as added, and not there"])


class Rights(unittest.TestCase):
    def work(self, folder, manifest, test):
        work = Path(folder).resolve() / "samples"
        (work / "app").mkdir(parents=True)
        if manifest is not None:
            (work / "app" / "kscript.json").write_text(json.dumps(manifest))
        (work / "app" / "a.test.kscript").write_text(test)
        return work

    def test_a_plain_test_gets_no_right(self):
        with tempfile.TemporaryDirectory() as folder:
            work = self.work(folder, None, "fn testA() { assert(true) }\n")
            self.assertEqual(samples.rights_of(work, "samples/app/a.test.kscript"), [])

    def test_the_service_follows_the_grant_and_the_listener_the_server(self):
        with tempfile.TemporaryDirectory() as folder:
            work = self.work(folder, {"dependencies": {"kscript/crypto": {"service": True}}},
                             "fn testA() { let at = test.server('site.kscript') }\n")
            (work / "app" / "site.kscript").write_text('import "kscript/crypto" as crypto\n')
            flags = samples.rights_of(work, "samples/app/a.test.kscript")
            self.assertEqual(flags[:3], ["--service", "local", "--listen"])
            self.assertRegex(flags[3], r"^127\.0\.0\.1:\d+$")

    def test_only_what_reaches_a_granted_library_gets_the_service(self):
        with tempfile.TemporaryDirectory() as folder:
            work = self.work(folder, {"dependencies": {"kscript/crypto": {"service": True}}},
                             'import "kscript/test" as test\nfn testA() { test.cli(["run", "plain.kscript"]) }\n')
            app = work / "app"
            (app / "plain.kscript").write_text('echo "kscript/crypto"\n')
            self.assertEqual(samples.rights_of(work, "samples/app/a.test.kscript"), [])
            (app / "b.test.kscript").write_text('import "./lib/keys.kscript"\n')
            (app / "lib").mkdir()
            (app / "lib" / "keys.kscript").write_text('import "kscript/crypto" as crypto\n')
            self.assertEqual(samples.rights_of(work, "samples/app/b.test.kscript"), ["--service", "local"])

    def test_a_project_inside_takes_its_own_libraries(self):
        with tempfile.TemporaryDirectory() as folder:
            work = self.work(folder, {}, 'import "kscript/clock" as clock\n')
            (work / "b.kscript").write_text('import "kscript/test" as test\n')
            projects = samples.projects_of(work)
            self.assertEqual(projects, [work, work / "app"])
            self.assertEqual(samples.libraries_of(work, projects), ["kscript/test"])
            self.assertEqual(samples.libraries_of(work / "app", projects), ["kscript/clock"])

    def test_the_service_is_never_skipped_when_it_is_missing(self):
        with tempfile.TemporaryDirectory() as folder:
            with self.assertRaises(ValueError):
                samples.with_services("kscript", Path(folder, "bin"), {})

    def test_only_a_named_test_of_a_decided_difference_gets_read(self):
        item = {"id": "X", "kind": "on purpose", "what": "w", "decision": "a.md:1", "gives": "read",
                "files": ["samples/a/a.test.kscript::One", "samples/a/a.kscript"]}
        self.assertEqual(samples.reads_of(samples.gaps([item])["samples/a/a.test.kscript"]), ["One"])
        for wrong in ({"gives": "write"}, {"kind": "gap"}, {"files": ["samples/a/a.test.kscript"]}):
            with self.assertRaises(ValueError):
                samples.gaps([dict(item, **wrong)])


class Silent(unittest.TestCase):
    def test_a_silent_difference_on_purpose_stands_on_the_moving_page(self):
        rows = [{"id": "A-1", "kind": "on purpose", "silent": True}, {"id": "A-7", "kind": "gap", "silent": True}]
        with tempfile.TemporaryDirectory() as folder:
            page = Path(folder, samples.MOVING)
            page.parent.mkdir()
            page.write_text("| Row |\n| A-7 | x |\n\n## Not there yet\n| A-1 | y |\n", encoding="utf-8")
            self.assertEqual(samples.silent_problems(Path(folder), rows),
                             [f"A-1 is silent and on purpose, and {samples.MOVING} does not say it"])
            page.write_text("| A-1 | x |\n| A-9 | z |\n", encoding="utf-8")
            self.assertEqual(samples.silent_problems(Path(folder), rows), [f"{samples.MOVING} names A-9, which is no row"])

    def test_a_file_written_around_a_gap_is_not_the_same(self):
        for kind, state in (("worked around", "gap"), ("on purpose", samples.ON_PURPOSE)):
            self.assertEqual(samples.state_of("a", True, {"a": [{"kind": kind}]}), state)


class After(unittest.TestCase):
    def test_a_file_waits_for_after_the_move_only_when_all_its_open_rows_do(self):
        later, now = {"kind": "gap", "after": True}, {"kind": "gap"}
        self.assertEqual(samples.state_of("a", True, {"a": [later]}), samples.AFTER_THE_MOVE)
        self.assertEqual(samples.state_of("a", True, {"a": [later, now]}), "gap")


class _Text:
    def __init__(self, text):
        self.text = text

    def read_text(self, encoding):
        return self.text


if __name__ == "__main__":
    unittest.main()
