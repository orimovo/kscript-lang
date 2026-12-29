import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

import ci_platforms

CI = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
SCRIPT = Path(ci_platforms.__file__).resolve()


def files(base=None, head=None):
    contents = {"BASE": base or {}, "HEAD": head or {}}
    return lambda rev, path: contents[rev].get(path)


class PlatformTests(unittest.TestCase):
    def test_plain_changes_run_on_linux_only(self):
        read = files(head={"src/foo.rs": "fn main() {}"})
        for paths in (["docs/ci-cd.md"], ["src/foo.rs"]):
            self.assertEqual(ci_platforms.platforms(paths, read), ci_platforms.LINUX)

    def test_platform_conditional_code_runs_everywhere(self):
        cases = [
            (["src/foo.rs"], files(head={"src/foo.rs": "#[cfg(windows)]\nfn f() {}"})),
            (["src/foo.rs"], files(base={"src/foo.rs": "#[cfg(unix)]\nfn f() {}"}, head={"src/foo.rs": "fn f() {}"})),
            (["tools/x.py"], files(head={"tools/x.py": "import sys\nsys.platform"})),
        ]
        for paths, read in cases:
            self.assertEqual(ci_platforms.platforms(paths, read), ci_platforms.FULL)

    def test_sensitive_paths_run_everywhere(self):
        for path in (".github/workflows/ci.yml", "Cargo.lock", "tests/installer/smoke.py", "src/os/Windows.rs"):
            self.assertEqual(ci_platforms.platforms([path], files()), ci_platforms.FULL)

    def test_unknown_diff_runs_everywhere(self):
        self.assertEqual(ci_platforms.platforms([], files()), ci_platforms.FULL)


class LibraryTests(unittest.TestCase):
    def test_the_command_and_its_settings_reach_the_libraries(self):
        for path in ("src/vm.rs", "src/compiler/scoped/inject.rs", "src/starters/app/README.md", "src/latests.rs",
                     "build.rs", "Cargo.lock", "image/Cargo.toml", "meter/src/lib.rs", "rust-toolchain.toml",
                     "examples/copy.kscript", "catalogue.json", "a-new-folder/x", ".github/workflows/ci-package-x64.yml",
                     ".github/workflows/compatibility.yml"):
            with self.subTest(path):
                self.assertTrue(ci_platforms.felt(["docs/ci-cd.md", path]))

    def test_other_changes_do_not(self):
        self.assertFalse(ci_platforms.felt([
            "README.md", "docs/ci-cd.md", "progress/x.md", "tests/cli.rs", "src/sockets/tests/heads.rs", "src/ir/tests.rs",
            "meter/src/tests.rs", "tools/check.py", ".github/workflows/docs.yml", "site/web.kscript", "install.sh"]))

    def test_an_unknown_diff_runs_them(self):
        self.assertTrue(ci_platforms.felt([]))
        run = subprocess.run([sys.executable, "-B", SCRIPT, "--libraries", "--base", "missing", "--head", "HEAD"],
                             capture_output=True, text=True, check=True)
        self.assertIs(json.loads(run.stdout), True)


class DocumentTests(unittest.TestCase):
    def test_documents_alone(self):
        self.assertTrue(ci_platforms.docs_only(
            ["docs/ci-cd.md", "docs/assets/logo.png", "plans/x.md", "progress/y.md"]))

    def test_any_other_path_is_more_than_documents(self):
        for path in ("src/vm.rs", "README.md", "tests/cli.rs", "tools/check.py", "site/web.kscript", "docsite/x.md",
                     "src/docs/x.md",
                     # The installer jobs run the commands of this one.
                     "docs/guide.md"):
            with self.subTest(path):
                self.assertFalse(ci_platforms.docs_only(["docs/ci-cd.md", path]))

    def test_an_unknown_diff_is_not_documents(self):
        self.assertFalse(ci_platforms.docs_only([]))
        run = subprocess.run([sys.executable, "-B", SCRIPT, "--docs", "--base", "missing", "--head", "HEAD"],
                             capture_output=True, text=True, check=True)
        self.assertIs(json.loads(run.stdout), False)


class PullRequestTests(unittest.TestCase):
    """A real repository in the state GitHub hands a pull request's run."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.git("init", "-q", "-b", "main")
        self.save("src/a.rs", "main")
        self.git("switch", "-qc", "work")
        self.save("src/b.rs", "work")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=CI", "-c", "user.email=ci@example.invalid", *args],
                              cwd=self.root, check=True, capture_output=True, text=True).stdout.strip()

    def save(self, path, text):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-qm", text)

    def chosen(self, *args):
        """The runners for `work` merged into main, as refs/pull/N/merge does it."""
        self.git("switch", "-q", "--detach", "main")
        self.git("merge", "-q", "--no-ff", "-m", "merge", "work")
        run = subprocess.run([sys.executable, "-B", SCRIPT, "--base", "HEAD^1", "--head", "HEAD",
                              *(args or ("--branch", "HEAD^2"))], cwd=self.root, check=True, capture_output=True, text=True)
        self.git("switch", "-q", "work")
        return json.loads(run.stdout)

    def test_early_mac_workers_require_matching_archive_inputs(self):
        def eligible():
            return self.chosen("--archive-match", "--branch", "HEAD^2")

        self.assertTrue(eligible())
        self.git("switch", "-q", "main")
        self.save("site/locale", "website")
        self.save("progress/build.md", "note")
        for name in ("PROGRESS.md", "SCRATCHPAD.md", "SUGGESTIONS.md"):
            self.save(name, "updated tracking notes")
        self.assertTrue(eligible())
        self.git("switch", "-q", "main")
        self.save("tests/a.rs", "new test")
        self.assertFalse(eligible())
        # Single-parent pushes have no Preflight PR head to restore.
        run = subprocess.run([sys.executable, "-B", SCRIPT, "--archive-match", "--head", "HEAD",
                              "--branch", "HEAD^2"], cwd=self.root, check=True, capture_output=True, text=True)
        self.assertIs(json.loads(run.stdout), False)

    def test_a_file_moved_into_the_documents_is_more_than_documents(self):
        self.git("mv", "src/a.rs", "docs.md")
        (self.root / "docs").mkdir()
        self.git("mv", "docs.md", "docs/a.md")
        self.git("commit", "-qm", "move")
        self.assertIs(self.chosen("--docs"), False)

    def test_the_run_that_can_merge_gets_every_platform(self):
        self.assertEqual(self.chosen(), ci_platforms.FULL)
        # Now main moves, so the queue has to update the branch before a merge.
        self.git("switch", "-q", "main")
        self.save("src/c.rs", "moved")
        self.git("switch", "-q", "work")
        self.assertEqual(self.chosen(), ci_platforms.LINUX)
        # The queue's update.
        self.git("merge", "-q", "-m", "update", "main")
        self.assertEqual(self.chosen(), ci_platforms.FULL)

    def test_a_branch_that_is_unknown_gets_every_platform(self):
        self.git("switch", "-q", "main")
        self.save("src/c.rs", "moved")
        self.git("switch", "-q", "work")
        self.assertEqual(self.chosen("--branch", "missing"), ci_platforms.FULL)
        self.assertEqual(self.chosen("--branch", ""), ci_platforms.FULL)


@unittest.skipUnless(shutil.which("jq") and shutil.which("bash"), "The gate runs on Linux, with jq")
class GateTests(unittest.TestCase):
    """The first step of ci-ok, on the results GitHub gives it."""

    def setUp(self):
        gate = CI.read_text(encoding="utf-8").split("\n  ci-ok:\n")[1]
        self.step = textwrap.dedent(gate.split("        run: |\n")[1].split("\n      - ")[0])
        self.jobs = gate.split("needs: [")[1].split("]")[0].split(", ")

        self.groups = {}
        for group in ("package-x64", "package-arm64", "package-apple-silicon", "benchmarks"):
            call = CI.read_text().split(f"\n  {group}:\n")[1].split("\n\n")[0]
            self.assertIn("needs: platforms", call)
            self.assertIn("candidate: ${{ inputs.candidate }}", call)
            workflow = (CI.parent / call.split("uses: ./.github/workflows/")[1].splitlines()[0]).read_text()
            self.assertIn("RUSTFLAGS: -D warnings", workflow)
            self.assertIn("KSCRIPT_TEST_DENY_WARNINGS: '1'", workflow)
            self.assertIn("value: ${{ toJSON(jobs) }}", workflow)
            self.groups[group] = re.findall(r"(?m)^  ([\w-]+):$", workflow.split("\njobs:\n")[1])

    def test_each_group_checks_every_child_even_on_aggregate_success(self):
        for group, jobs in self.groups.items():
            self.assertFalse(self.passes(**{group.replace("-", "_"): "missing"}))
            for job in jobs:
                for result in ("failure", "cancelled", "skipped", "missing"):
                    with self.subTest(group=group, job=job, result=result):
                        self.assertFalse(self.passes(**{job.replace("-", "_"): result}))

    def passes(self, os=ci_platforms.FULL, event="pull_request", catalogue="true", felt="true", passed="90", docs="false",
               native="true", candidate="", **results):
        needs = {job: {"result": results.get(job.replace("-", "_"), "success"), "outputs": {}} for job in self.jobs}
        needs["platforms"]["outputs"] = {
            "os": json.dumps(os), "catalogue": catalogue, "libraries": felt, "docs": docs} if os else {}
        for group, jobs in self.groups.items():
            checks = {job: {"result": results.get(job.replace("-", "_"), "success"), "outputs": {}}
                      for job in jobs if results.get(job.replace("-", "_")) != "missing"}
            if "libraries" in checks and passed is not None:
                checks["libraries"]["outputs"]["passed"] = passed
            if results.get(group.replace("-", "_")) != "missing":
                needs[group]["outputs"]["checks"] = json.dumps(checks)
        run = subprocess.run(["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", self.step],
                             env={"PATH": "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin", "EVENT": event,
                                  "CANDIDATE": candidate, "NATIVE": native, "NEEDS": json.dumps(needs)}, capture_output=True, text=True)
        return run.returncode == 0

    def test_every_other_job_is_needed(self):
        jobs = set(re.findall(r"(?m)^  ([\w-]+):$", CI.read_text(encoding="utf-8").split("\njobs:\n")[1]))
        self.assertEqual(jobs - {"ci-ok"}, set(self.jobs))

    def test_only_success_passes(self):
        self.assertTrue(self.passes())
        for job in self.jobs:
            for result in ("failure", "cancelled", "skipped"):
                with self.subTest(job=job, result=result):
                    self.assertFalse(self.passes(**{job.replace("-", "_"): result}))

    def test_native_checks_require_an_explicit_exemption(self):
        self.assertTrue(self.passes(candidate="a" * 40, package_intel="skipped"))
        self.assertFalse(self.passes(candidate="a" * 40, package_intel="failure"))
        self.assertFalse(self.passes(native="false", package_intel="skipped"))
        self.assertTrue(self.passes(native="false", package_native="skipped"))
        self.assertFalse(self.passes(native="false", package_native="failure"))
        self.assertFalse(self.passes(native="", package_native="skipped"))
        self.assertFalse(self.passes(event="queue", package_native="skipped"))

    def test_a_job_may_be_skipped_only_for_its_reason(self):
        platforms = dict(package_linux_arm64_minimal="skipped", package_linux_arm64="skipped", package_apple_silicon="skipped")
        self.assertTrue(self.passes(os=ci_platforms.LINUX, **platforms))
        self.assertFalse(self.passes(os=ci_platforms.FULL, **platforms))
        self.assertFalse(self.passes(os=None, **platforms))
        self.assertFalse(self.passes(os=ci_platforms.LINUX, **{**platforms, "package_apple_silicon": "failure"}))
        self.assertFalse(self.passes(os=ci_platforms.LINUX, tests="skipped", **platforms))
        self.assertTrue(self.passes(catalogue="false", site="skipped"))
        self.assertTrue(self.passes(event="push", site="skipped"))
        self.assertFalse(self.passes(event="workflow_dispatch", site="skipped"))
        self.assertTrue(self.passes(felt="false", libraries="skipped", passed=None))
        self.assertFalse(self.passes(event="push", libraries="skipped", passed=None))
        self.assertFalse(self.passes(felt="false", libraries="failure"))

    def test_documents_alone_skip_what_builds_a_release(self):
        skipped = {name: "skipped" for name in (
            "package", "package_linux_dev", "package_install", "package_growth", "package_attacks", "package_linux_arm64",
            "package_apple_silicon", "benchmarks", "site", "libraries")}
        given = dict(os=ci_platforms.LINUX, catalogue="false", felt="false", passed=None, **skipped)
        self.assertTrue(self.passes(docs="true", **given))
        self.assertFalse(self.passes(docs="false", **given))
        self.assertFalse(self.passes(docs="", **given))
        self.assertFalse(self.passes(docs="true", **{**given, "tests": "skipped"}))
        self.assertFalse(self.passes(docs="true", **{**given, "benchmarks": "failure"}))

    def test_library_tests_that_ran_nothing_do_not_pass(self):
        for passed in (None, "", "0", "unknown", "-1"):
            with self.subTest(passed):
                self.assertFalse(self.passes(passed=passed))


if __name__ == "__main__":
    unittest.main()
