"""The parts of starter_upgrade.py that need no release and no build."""
from io import BytesIO
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock
from zipfile import ZipFile

import starter_upgrade


def index(*lists):
    return json.dumps({"sha256": {name: "0" for name in (starter_upgrade.CATALOG, *lists)}})


def archive(*names, lists=()):
    data = BytesIO()
    with ZipFile(data, "w") as zipped:
        for name in names:
            zipped.writestr(name, index(*lists) if name == starter_upgrade.INDEX else "x")
    return data.getvalue()


class StarterUpgradeTest(unittest.TestCase):
    def test_the_last_release_is_the_highest_number(self):
        refs = "a\trefs/tags/v0.9.0\nb\trefs/tags/v0.16.0\nc\trefs/tags/v0.2.0\nd\trefs/tags/v1.0.0-rc.1\n"
        self.assertEqual(starter_upgrade.last_release(refs), "0.16.0")
        with self.assertRaises(ValueError):
            starter_upgrade.last_release("a\trefs/tags/fmt/v1.0.0\n")

    def test_the_archive_is_the_one_of_this_system(self):
        self.assertEqual(starter_upgrade.archive_name("Linux", "x86_64"), "kscript-linux-x64-dev.zip")
        self.assertEqual(starter_upgrade.archive_name("Darwin", "arm64"), "kscript-macos-arm64-dev.zip")

    def test_only_named_files_leave_the_archive_and_a_signature_may_be_missing(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            starter_upgrade.unpack(archive("kscript", starter_upgrade.CATALOG, "../other"), folder)
            self.assertEqual(sorted(p.name for p in folder.iterdir()),
                             ["kscript", starter_upgrade.CATALOG])
            with self.assertRaises(ValueError):
                starter_upgrade.unpack(archive("kscript"), folder)

    def test_the_list_of_rights_comes_only_to_a_comparison_of_signed_builds(self):
        names = ("kscript", starter_upgrade.CATALOG, starter_upgrade.RIGHTS)
        for signed in (False, True):
            with tempfile.TemporaryDirectory() as folder:
                starter_upgrade.unpack(archive(*names), Path(folder), signed)
                self.assertEqual((Path(folder) / starter_upgrade.RIGHTS).exists(), signed)
        with tempfile.TemporaryDirectory() as folder, self.assertRaisesRegex(ValueError, "no kscript-rights"):
            starter_upgrade.unpack(archive(*names[:2]), Path(folder), True)

    def test_the_store_gets_the_bundle_of_the_catalogue_that_the_release_names(self):
        with tempfile.TemporaryDirectory() as folder:
            kscript = Path(folder) / "kscript"
            named = kscript.with_name(starter_upgrade.INDEX)
            # A release from before the store.
            named.write_text(index(starter_upgrade.RIGHTS), encoding="utf-8")
            self.assertFalse(starter_upgrade.fill_store(kscript, Path(folder) / "home"))
            named.write_text(index(starter_upgrade.BUNDLE), encoding="utf-8")
            for said, tag in (("Put 3 libraries in the store", "catalog/7.1"),
                              ("Put 3 libraries in the store. It lacks: a", "catalog/7.1"),
                              ("Put 3 libraries in the store", "../7.1")):
                run = mock.Mock(side_effect=[mock.Mock(returncode=0, stdout=f"{tag} is signed\n".encode()),
                                             mock.Mock(returncode=0, stdout=f"{said}\n".encode())])
                with mock.patch.object(starter_upgrade.subprocess, "run", run), \
                        mock.patch.object(starter_upgrade, "fetch", return_value=b"bundle") as fetch:
                    if "lacks" in said or ".." in tag:
                        with self.assertRaises(ValueError):
                            starter_upgrade.fill_store(kscript, Path(folder) / "home")
                        continue
                    self.assertTrue(starter_upgrade.fill_store(kscript, Path(folder) / "home"))
                    self.assertEqual(fetch.call_args.args[0], "https://github.com/orimovo/kscript-libraries/"
                                     "releases/download/catalog%2F7.1/kscript-bundle-v1.zip")
                    self.assertEqual(run.call_args.kwargs["input"], b"bundle")

    def test_a_signed_release_gives_each_list_that_its_index_names(self):
        names = ("kscript", starter_upgrade.CATALOG, starter_upgrade.INDEX)
        # 0.22.1 came before the lists of the versions.
        for lists in ((starter_upgrade.RIGHTS,), starter_upgrade.LISTS):
            with tempfile.TemporaryDirectory() as folder:
                starter_upgrade.unpack(archive(*names, *lists, lists=lists), Path(folder), True)
                found = {path.name for path in Path(folder).iterdir()}
                self.assertEqual(found, {*names, *lists})
        for gone in starter_upgrade.LISTS:
            rest = [name for name in starter_upgrade.LISTS if name != gone]
            with tempfile.TemporaryDirectory() as folder, self.assertRaisesRegex(ValueError, f"has no {gone}"):
                starter_upgrade.unpack(archive(*names, *rest, lists=starter_upgrade.LISTS), Path(folder), True)

    def test_the_new_build_gets_each_list_that_its_index_names(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "built").mkdir()
            program = root / "built/program"
            program.write_text("x")
            catalogue = root / "built/other.json"
            catalogue.write_text("x")
            for name in starter_upgrade.BESIDE[2:]:
                (root / "built" / name).write_text(name)
            for number, lists in enumerate(((), starter_upgrade.LISTS)):
                (root / "built" / starter_upgrade.INDEX).write_text(index(*lists))
                for name in lists:
                    (root / "built" / name).write_text(name)
                installed = root / f"installed{number}"
                installed.mkdir()
                starter_upgrade.install(program, catalogue, installed)
                found = {path.name for path in installed.iterdir()}
                self.assertEqual(found, {*starter_upgrade.BESIDE, *lists})
            (root / "built" / starter_upgrade.LISTS[-1]).unlink()
            (root / "again").mkdir()
            with self.assertRaisesRegex(ValueError, "is missing"):
                starter_upgrade.install(program, catalogue, root / "again")

    def test_a_signed_comparison_installs_the_new_build_and_says_why_it_cannot(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "built").mkdir()
            (root / "installed").mkdir()
            program = root / "built/program"
            program.write_text("#!/bin/sh\necho '{\"code\":\"KS_IDE_INTEGRITY\"}'\nexit 3\n")
            program.chmod(0o755)
            catalogue = root / "built/other.json"
            catalogue.write_text("x")
            with self.assertRaisesRegex(ValueError, "is missing"):
                starter_upgrade.install(program, catalogue, root / "installed")
            for name in (*starter_upgrade.BESIDE[2:], starter_upgrade.RIGHTS):
                (root / "built" / name).write_text(name)
            (root / "built" / starter_upgrade.INDEX).write_text(index(starter_upgrade.RIGHTS))
            kscript = starter_upgrade.install(program, catalogue, root / "installed")
            self.assertEqual((root / "installed" / starter_upgrade.CATALOG).read_text(), "x")
            with self.assertRaisesRegex(ValueError, "ended with 3 and said: .*KS_IDE_INTEGRITY"):
                starter_upgrade.check_signatures(kscript)

    def test_every_listed_right_of_before_has_to_be_there_after(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "kscript.json").write_text(json.dumps(
                {"dependencies": {"kscript/sql": {}, "kscript/web": {}, "kscript/gone": {}}}))
            replies = {"kscript/sql": {"result": {"listedRights": ["service"]}}, "kscript/web": {"result": {}},
                       "kscript/gone": {"diagnostics": [{"code": "KS_IMPORT"}]}}

            class Project:
                pass

            project = Project()
            project.folder = Path(folder)
            project.run = lambda *args: (0, replies[args[3]])
            held = starter_upgrade.listed_rights(project)
        self.assertEqual(held, {"kscript/sql": ["service"]})
        self.assertEqual(starter_upgrade.lost_rights(held, held), [])
        self.assertEqual(starter_upgrade.lost_rights(held, {}), ["kscript/sql service"])
        self.assertEqual(starter_upgrade.lost_rights(held, {"kscript/sql": ["write"]}), ["kscript/sql service"])

    def test_a_release_candidate_is_checked_as_the_last_release_too(self):
        steps = (Path(starter_upgrade.__file__).resolve().parents[1] / ".github/workflows/tests.yml").read_text(
            encoding="utf-8")
        step = steps.split("name: Move the starters of the last release to this build")[1].split("\n      - ")[0]
        self.assertIn("CANDIDATE: ${{ inputs.candidate }}", step)
        self.assertIn('if [[ -n "$CANDIDATE" ]]', step)
        self.assertIn('--old "$old/kscript" --new target/debug/kscript --signed', step)

    def test_an_update_owes_only_what_worked_before(self):
        before = {"check": None, "test": None, "a": None, "b": "KS_GRANT"}
        self.assertEqual(starter_upgrade.worse(before, dict(before)), [])
        self.assertEqual(starter_upgrade.worse(before, before | {"b": None}), [])
        self.assertEqual(starter_upgrade.worse(before, before | {"a": "KS_GRANT"}), ["a"])
        self.assertEqual(starter_upgrade.worse(before, before | {"b": "KS_CALL"}), ["b"])
        gone = {key: value for key, value in before.items() if key != "a"}
        self.assertEqual(starter_upgrade.worse(before, gone), ["a"])

    def test_the_tests_inside_a_library_may_come_and_go_with_its_version(self):
        before = {"./tests/a a": "KS_GRANT", "./libraries/kscript-web/src/index.kscript old": None}
        after = {"./tests/a a": "KS_GRANT"}
        self.assertEqual(starter_upgrade.worse(before, after), [])
        for code, found in (("KS_GRANT", []), ("KS_CALL", ["./kscript-web/src/index.kscript new"])):
            new = after | {"./kscript-web/src/index.kscript new": code}
            self.assertEqual(starter_upgrade.worse(before, new), found)

    def test_each_test_of_a_reply_keeps_its_own_outcome(self):
        reply = {"result": {"cases": [
            {"file": "t", "name": "a", "passed": True},
            {"file": "t", "name": "b", "passed": False, "diagnostic": {"code": "KS_GRANT"}},
        ]}}
        self.assertEqual(starter_upgrade.outcomes("test", 1, reply),
                         {"test": None, "t a": None, "t b": "KS_GRANT"})
        empty = {"diagnostics": [{"code": "KS_TEST_EMPTY"}]}
        self.assertEqual(starter_upgrade.outcomes("test", 1, empty), {"test": "KS_TEST_EMPTY"})
        self.assertEqual(starter_upgrade.outcomes("check", 0, {"result": {}}), {"check": None})

    def test_the_known_fence_break_is_the_only_refusal_that_is_stepped_over(self):
        cause = {"code": "KS_SYNTAX", "message": starter_upgrade.FENCE_ERROR, "file": "v.kscript", "span": {}}
        conflict = {"code": "KS_PACKAGE_CONFLICT"}
        reply = {"diagnostics": [conflict, cause]}
        self.assertTrue(starter_upgrade.only_the_fence("issues", "0.24.1", reply))
        self.assertTrue(starter_upgrade.only_the_fence("issues", "0.24.1-rc.1", reply))
        self.assertFalse(starter_upgrade.only_the_fence("issues", "0.25.0", reply))
        self.assertFalse(starter_upgrade.only_the_fence("web", "0.24.1", reply))
        for causes in ([], [cause, {**cause, "code": "KS_NAME"}], [{**cause, "message": "Expected )"}]):
            other = {"diagnostics": [conflict, *causes]}
            self.assertFalse(starter_upgrade.only_the_fence("issues", "0.24.1", other))

    def test_a_checkout_with_the_number_of_the_last_release_gets_the_next(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            other = '[[package]]\nname = "kscript-meter"\nversion = "0.24.1"\n\n'
            toml = '[package]\nname = "kscript"\ndefault-run = "kscript"\nversion = "{}"\nedition = "2024"\n'
            lock = other + '[[package]]\nname = "kscript"\nversion = "{}"\ndependencies = []\n'
            (folder / "Cargo.toml").write_text(toml.format("0.24.1"))
            (folder / "Cargo.lock").write_text(lock.format("0.24.1"))
            # The next release has its own number, and so has a candidate.
            self.assertIsNone(starter_upgrade.number(folder, "0.24.0"))
            self.assertEqual(starter_upgrade.number(folder, "0.24.1"), "0.24.2")
            self.assertEqual((folder / "Cargo.toml").read_text(), toml.format("0.24.2"))
            self.assertEqual((folder / "Cargo.lock").read_text(), lock.format("0.24.2"))
            (folder / "Cargo.toml").write_text(toml.format("0.24.1"))
            with self.assertRaises(ValueError):
                starter_upgrade.number(folder, "0.24.1")

    def test_the_documented_step_moves_only_the_fences_that_are_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            (folder / "views.kscript").write_bytes(
                b"view A() {\n    ```html\n<p>a</p>\n    ```\n}\nview B() {\n    ```html\n    <p>b</p>\n    ```\n}\n")
            self.assertEqual(starter_upgrade.move_fences(folder), ["views.kscript"])
            self.assertEqual((folder / "views.kscript").read_bytes(),
                             b"view A() {\n    ```html\n<p>a</p>\n```\n}\nview B() {\n    ```html\n    <p>b</p>\n    ```\n}\n")
            self.assertEqual(starter_upgrade.move_fences(folder), [])

    def test_the_change_list_of_the_coming_release_names_what_needs_hand_changes(self):
        with tempfile.TemporaryDirectory() as folder:
            progress = Path(folder) / "progress"
            progress.mkdir()
            (progress / "2027-01-01-release-0-18-0.md").write_text(
                "# KScript 0.18.0: changes since 0.17.0\n\nStarters to change by hand: web, api.\n")
            self.assertEqual(starter_upgrade.hand_changes(Path(folder), "0.17.0"), {"web", "api"})
            # It ends with the next release, without a change of code.
            self.assertEqual(starter_upgrade.hand_changes(Path(folder), "0.18.0"), set())
            (progress / "2027-02-01-release-0-19-0.md").write_text(
                "# KScript 0.19.0: changes since 0.18.0\nStarters to change by hand: wbe\n")
            with self.assertRaises(ValueError):
                starter_upgrade.hand_changes(Path(folder), "0.18.0")
