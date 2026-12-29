"""The ecosystem runner on made-up lists and results. Nothing here runs a compiler."""
import contextlib
import io
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
from unittest import mock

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
    def test_compatibility_matrix_has_every_extra_lane_exactly_once(self):
        workflow = (Path(e.__file__).parents[1] / ".github/workflows/compatibility.yml").read_text()
        matrix = workflow.split("\n  ecosystem:\n", 1)[1].split("    runs-on:", 1)[0]
        self.assertIn("lane: [default, long]", matrix)
        self.assertIn("part: [packages, rest, queues, deaths]", matrix)
        platforms = workflow.split("\n  platform-packages:\n")[1].split("    runs-on:", 1)[0]
        self.assertIn("os: [macos-15, windows-2022]", platforms)
        self.assertIn("lane: [default, long, documents, interfaces]", platforms)
        self.assertCountEqual(e.LANES["packages"], ["long", "documents", "interfaces"])
        self.assertIn("LANE: ${{ matrix.lane }}", workflow)
        self.assertIn("if: matrix.part == 'integration'", workflow)
        self.assertIn("--targets build,native,vm", workflow)
        extra = re.findall(r"\{os: ubuntu-24.04, part: (\w+), lane: (\w+)\}", matrix)
        self.assertCountEqual(extra, [(part, lane) for part, lanes in e.LANES.items()
                                      for lane in lanes if lane != "long"])
        for part, lanes in e.LANES.items():
            self.assertIn("long", lanes)
            assigned = set()
            for lane, scripts in lanes.items():
                self.assertFalse(assigned & scripts)
                assigned.update(scripts)
                for script in scripts:
                    args = ["-B", "tests/redis_server.py", "python3", "-B", script]
                    self.assertEqual(e.lane_for(args, part), lane)
            self.assertEqual(e.lane_for(["-B", "tests/future.py"], part), "default")

    def test_slow_package_scripts_share_the_two_shorter_workers(self):
        for script, lane in (("static_files", "interfaces"), ("http_answers", "documents"),
                             ("io_files", "documents")):
            args = ["-B", f"tests/{script}.py"]
            self.assertEqual(e.lane_for(args, "packages"), lane)
            self.assertEqual(e.lane_for(args, "rest"), "default")

    def test_a_lane_where_nothing_passed_hides_no_count_of_the_others(self):
        workflow = (Path(e.__file__).parents[1] / ".github/workflows/compatibility.yml").read_text()
        job = workflow.split("\n  ecosystem:\n", 1)[1].split("    steps:", 1)[0]
        self.assertIn("passed: ${{ steps.libraries.outputs.passed != '0' && steps.libraries.outputs.passed || '' }}", job)

    def test_comparison_checkout_uses_only_the_requested_commit(self):
        workflow = (Path(e.__file__).parents[1] / ".github/workflows/compatibility.yml").read_text()
        setup = workflow.split("- id: local-base", 1)[1]
        script = textwrap.dedent(setup.split("run: |", 1)[1].split("      - uses:", 1)[0])
        self.assertIn("inputs.base && steps.local-base.outputs.ready != 'true'", setup)
        with tempfile.TemporaryDirectory() as root:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=root, text=True).strip()

            git("init", "-q")
            git("-c", "user.name=test", "-c", "user.email=test@example.invalid",
                "commit", "--allow-empty", "-m", "comparison")
            sha = git("rev-parse", "HEAD")
            output = Path(root, "output")
            for ref in ("0" * 40, "HEAD", sha):
                subprocess.run(["bash", "-c", script], cwd=root, check=True,
                               env=dict(os.environ, BASE_SHA=ref, GITHUB_OUTPUT=str(output)))
                self.assertEqual(output.exists(), ref == sha)
            self.assertEqual(output.read_text().strip(), "ready=true")
            self.assertEqual(git("-C", "target/base", "rev-parse", "HEAD"), sha)

    def test_service_lanes_prepare_redis_before_running_the_list(self):
        workflow = (Path(e.__file__).parents[1] / ".github/workflows/compatibility.yml").read_text()
        setup = workflow.split("\n  ecosystem:\n", 1)[1].split("      - name: Run every library test", 1)[0]
        self.assertIn("""      - name: Prepare Redis for service checks
        if: runner.os == 'Linux' && matrix.part != 'packages'
        uses: ./.github/actions/apt
        with:
          package: redis-server""", setup)

    def test_slow_checks_have_independent_stores(self):
        def lane(part, script):
            return e.lane_for(["-B", "tests/redis_server.py", "python3", "-B", f"tests/{script}.py"], part)
        self.assertEqual(lane("queues", "schedule"), "schedule")
        self.assertEqual(lane("queues", "workers"), "default")
        self.assertEqual(lane("rest", "rooms"), "rooms")
        self.assertEqual(lane("rest", "mail_smtp"), "mail")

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


CLI = """#!/bin/sh
echo '{"result": {"cases": [{"file": "libraries/kscript-a/a.kscript", "name": "t", "passed": true}]}}'
"""


@unittest.skipUnless(shutil.which("bash") and sys.platform != "win32", "The lists are bash scripts")
class Lists(unittest.TestCase):
    """Real lists in a made-up libraries folder, run as CI runs them."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        self.put("cli", CLI).chmod(0o755)
        self.put("tests/good.py", "")
        self.put("tests/bad.py", "import sys\nprint('KS_FIELD')\nsys.exit(3)")
        self.put(e.PACKAGES, 'set -euo pipefail\nrunner=python3\n"$runner" -B tests/good.py "$1"\n"$1" test libraries\n')

    def put(self, path, text):
        target = self.root / "libraries" / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")
        return target

    def run_it(self, *more):
        output, cli = self.root / "output", self.root / "libraries/cli"
        run = subprocess.run([sys.executable, "-B", e.__file__, "run", "--libraries", self.root / "libraries",
                              "--kscript", cli, "--catalog", cli, "--output", output, *more],
                             env={"PATH": "/usr/bin:/bin:/usr/local/bin", "GITHUB_OUTPUT": str(self.root / "given")},
                             capture_output=True, text=True)
        results = json.loads((output / "ecosystem.json").read_text(encoding="utf-8"))["results"]
        given = (self.root / "given").read_text(encoding="utf-8").splitlines()
        self.assertEqual(given[-1], f"passed={e.counts(results)[e.PASS]}")
        self.assertEqual(run.returncode, 1 if e.broken(results) else 0, run.stderr)
        return {row["check"]: (row["status"], row["code"]) for row in results}

    def test_a_passing_run_names_every_check(self):
        self.assertEqual(self.run_it(), {
            "tests/good.py": (e.PASS, None), "kscript test libraries: unit tests": (e.PASS, None),
            e.SERVICES: (e.SKIP, None)})

    def test_a_list_goes_on_after_a_failure(self):
        self.put(e.SERVICES, 'set -euo pipefail\nfor name in bad good; do python3 -B "tests/$name.py" "$1" --entry "$name"; done\n'
                             'test "$(python3 -c \'print(1)\')" = 1\nexport A=1\npython3 -B tests/bad.py "$1" "$2"\n')
        found = self.run_it("--service", self.root / "service")
        self.assertEqual(found.pop("kscript test libraries: unit tests"), (e.PASS, None))
        self.assertEqual(found, {
            "tests/good.py": (e.PASS, None), "tests/bad.py --entry bad": (e.FAIL, "KS_FIELD"),
            "tests/good.py --entry good": (e.PASS, None), "tests/bad.py": (e.FAIL, "KS_FIELD")})

    def test_a_list_that_ends_early_is_a_failure(self):
        for text in ("exit 0\n", "python3 -B tests/good.py\nfalse\n", "python3 -B tests/good.py\nmissing-command\n"):
            self.put(e.SERVICES, "set -e\n" + text)
            with self.subTest(text):
                self.assertEqual(self.run_it("--service", self.root / "service")[e.SERVICES][0], e.FAIL)
        (self.root / "libraries" / e.SERVICES).unlink()
        self.assertEqual(self.run_it("--service", self.root / "service")[e.SERVICES][0], e.FAIL)

    def test_a_check_that_fails_once_is_unstable(self):
        # Each run of it adds a line, and only the first fails.
        shaky = "from pathlib import Path\nimport sys\nran = Path(__file__).with_suffix('.ran')\n" \
                "with ran.open('a') as file: print('x', file=file)\nsys.exit(ran.read_text().count('x') < 2)"
        self.put("tests/shaky.py", shaky)
        self.put(e.SERVICES, 'python3 -B tests/shaky.py\n')
        self.assertEqual(self.run_it("--service", self.root / "service")["tests/shaky.py"][0], e.PASS)
        report = (self.root / "output/ecosystem.md").read_text(encoding="utf-8")
        self.assertIn("tests/shaky", report)

    def test_a_change_that_breaks_much_is_not_repeated(self):
        for number in range(e.REPEATS + 2):
            self.put(f"tests/f{number}.py", "from pathlib import Path\nimport sys\n"
                                            "with Path(__file__).with_suffix('.ran').open('a') as file: print('x', file=file)\nsys.exit(1)")
        self.put(e.SERVICES, f'for n in $(seq 0 {e.REPEATS + 1}); do python3 -B "tests/f$n.py"; done\n')
        found = self.run_it("--service", self.root / "service")
        ran = [(self.root / f"libraries/tests/f{number}.ran").read_text().count("x") for number in range(e.REPEATS + 2)]
        self.assertEqual(ran, [2] * e.REPEATS + [1, 1])
        self.assertEqual([found[f"tests/f{number}.py"][0] for number in range(e.REPEATS + 2)], [e.FAIL] * (e.REPEATS + 2))

    def test_a_check_that_does_not_end_is_a_failure(self):
        slow = self.put("tests/slow.py", "import time\nprint('KS_TYPE', flush=True)\ntime.sleep(30)")
        (self.root / "logs").mkdir()
        e.check(["-B", str(slow)], self.root, seconds=1)
        row = json.loads((self.root / "results.jsonl").read_text(encoding="utf-8"))
        self.assertEqual((row["status"], row["code"], row["detail"]), (e.FAIL, "KS_TYPE", e.TIMEOUT))


    def test_the_services_list_is_asked_for_a_part(self):
        # The libraries say which check is in which part.
        self.put("tests/long.py", "")
        self.put(e.SERVICES, 'if [[ "$KSCRIPT_TEST_PART" == deaths ]]; then python3 -B tests/long.py\n'
                             'else python3 -B tests/good.py --entry "$KSCRIPT_TEST_PART"; fi\n')
        service = ["--service", self.root / "service"]
        self.assertEqual(set(self.run_it(*service, "--part", "deaths")), {"tests/long.py"})
        self.assertEqual(set(self.run_it(*service, "--part", "rest")), {"tests/good.py --entry rest"})
        # The packages list is a part of its own, and runs without the native service.
        self.assertEqual(set(self.run_it("--part", e.LISTED)), {"tests/good.py", "kscript test libraries: unit tests"})

    def test_lanes_partition_new_scripts_and_redis_commands_and_preserve_failures(self):
        self.put("tests/redis_server.py", "import sys; print('KS_TIME'); sys.exit(2)")
        self.put("tests/future.py", "")
        self.put(e.SERVICES, """set -eu
python3 -c 'print(1)' >/dev/null
python3 -B tests/redis_server.py python3 -B tests/worker_deaths.py
python3 -B tests/future.py
python3 -B tests/good.py --entry tests/worker_deaths.py
""")
        service = ["--service", self.root / "service", "--part", "deaths"]
        both = self.run_it(*service)
        short = self.run_it(*service, "--lane", "default")
        long = self.run_it(*service, "--lane", "long")
        self.assertEqual(long, {"tests/redis_server.py python3 -B tests/worker_deaths.py": (e.FAIL, "KS_TIME")})
        self.assertEqual(set(short), {"tests/future.py", "tests/good.py --entry tests/worker_deaths.py"})
        self.assertEqual(short | long, both)

    def test_generators_pull_every_named_case_and_retain_failed_results(self):
        self.put(e.SERVICES, 'set -eu\npython3 -B tests/make_files.py "$1" "$2" fixture\n')
        self.put("tests/make_files.py", """import sys
if sys.argv[1:] == ["--list"]:
    print("part-one future part-two")
else:
    assert sys.argv[3] == "fixture"
    if sys.argv[4] == "--only=future":
        print("KS_FIELD")
        sys.exit(3)
""")
        results = self.run_it("--service", self.root / "service", "--part", "deaths", "--lane", "generators")
        self.assertEqual(results, {
            "tests/make_files.py fixture --only=part-one": (e.PASS, None),
            "tests/make_files.py fixture --only=part-two": (e.PASS, None),
            "tests/make_files.py fixture --only=future": (e.FAIL, "KS_FIELD"),
        })

    def test_project_lanes_partition_the_whole_list_including_failures_and_new_cases(self):
        self.put(e.SERVICES, 'set -eu\npython3 -B tests/new_projects.py "$1" "$2" fixture\n')
        self.put("tests/new_projects.py", """import sys
if sys.argv[1:] == ["--list"]:
    print("future deployments-sqlite matrix-1 matrix-99")
else:
    assert sys.argv[3] == "fixture"
    if sys.argv[4] == "--only=matrix-99":
        print("KS_FIELD")
        sys.exit(3)
""")
        args = ["--service", self.root / "service", "--part", "queues", "--lane"]
        projects = self.run_it(*args, "projects")
        state = self.run_it(*args, "state")
        self.assertEqual(projects, {
            "tests/new_projects.py fixture --only=future": (e.PASS, None),
            "tests/new_projects.py fixture --only=deployments-sqlite": (e.PASS, None),
        })
        self.assertEqual(state, {
            "tests/new_projects.py fixture --only=matrix-1": (e.PASS, None),
            "tests/new_projects.py fixture --only=matrix-99": (e.FAIL, "KS_FIELD"),
        })

    def test_a_preselected_generator_is_not_expanded_twice(self):
        self.put(e.SERVICES, 'set -eu\npython3 -B tests/new_projects.py "$1" "$2" --only=matrix-1\n')
        self.put("tests/new_projects.py", 'import sys\nassert sys.argv[3:] == ["--only=matrix-1"]')
        results = self.run_it("--service", self.root / "service", "--part", "queues", "--lane", "projects")
        self.assertEqual(results, {"tests/new_projects.py --only=matrix-1": (e.PASS, None)})

    def test_broken_generator_listing_fails_the_list(self):
        self.put(e.SERVICES, 'set -eu\npython3 -B tests/new_projects.py "$1" "$2"\n')
        self.put("tests/new_projects.py", 'print("dup dup")')
        results = self.run_it("--service", self.root / "service", "--part", "queues", "--lane", "projects")
        self.assertEqual(results[e.SERVICES][0], e.FAIL)

    def test_rest_lanes_cover_the_list_once_even_for_new_checks(self):
        self.put(e.SERVICES, """set -eu
for script in good portable database_command rooms storage mail readme_examples; do
  python3 -B tests/$script.py "$1"
done
python3 -B tests/storage.py "$1" --entry second
""")
        for script in ("portable", "database_command", "rooms", "storage", "mail", "readme_examples"):
            self.put(f"tests/{script}.py", "")
        service = ["--service", self.root / "service", "--part", "rest"]
        original = self.run_it(*service)
        combined = {}
        for lane in ("default", *e.LANES["rest"]):
            partial = self.run_it(*service, "--lane", lane)
            self.assertFalse(combined.keys() & partial.keys())
            combined.update(partial)
        self.assertEqual(combined, original)

    def test_package_lanes_include_new_checks_and_fail_on_empty_selection(self):
        self.put("tests/reload.py", "")
        self.put(e.PACKAGES, "python3 -B tests/reload.py\npython3 -B tests/good.py\n")
        self.assertEqual(set(self.run_it("--part", "packages", "--lane", "long")), {"tests/reload.py"})
        self.assertEqual(set(self.run_it("--part", "packages", "--lane", "default")), {"tests/good.py"})
        self.put(e.PACKAGES, "python3 -B tests/good.py\n")
        self.assertEqual(self.run_it("--part", "packages", "--lane", "long")[e.PACKAGES][0], e.FAIL)

    def test_a_part_that_runs_nothing_is_a_failure(self):
        self.put(e.SERVICES, 'if [[ "$KSCRIPT_TEST_PART" == "" ]]; then python3 -B tests/good.py; fi\n')
        self.assertEqual(self.run_it("--service", self.root / "service", "--part", "queues")[e.SERVICES][0], e.FAIL)

    def test_a_check_is_named_while_it_runs(self):
        go = self.root / "go"
        self.put("tests/slow.py", f"import os, time\nfor _ in range(600):\n    if os.path.exists({str(go)!r}): break\n    time.sleep(0.05)")
        self.put(e.SERVICES, "python3 -B tests/slow.py\n")
        cli = self.root / "libraries/cli"
        run = subprocess.Popen([sys.executable, "-B", e.__file__, "run", "--libraries", self.root / "libraries", "--kscript", cli,
                                "--catalog", cli, "--output", self.root / "output", "--service", self.root / "service"],
                               env={"PATH": "/usr/bin:/bin:/usr/local/bin"}, stdout=subprocess.PIPE, text=True)
        self.addCleanup(run.communicate)
        try:
            for line in run.stdout:
                if "tests/slow.py" in line:
                    break
            else:
                self.fail("the check was never named")
            self.assertIsNone(run.poll(), "named only after the run ended")
        finally:
            go.touch()
        # And again when it ends, with what became of it.
        self.assertTrue(any("tests/slow.py" in line and e.PASS in line for line in run.stdout))


    @unittest.skipIf(sys.platform == "win32", "A stopped check is ended with its group, which Windows has not")
    def test_a_stopped_check_leaves_nothing_running(self):
        late = self.root / "late"
        # As the queue tests start: the test is a program of the one that the check starts.
        self.put("tests/child.py", f"import time\ntime.sleep(3)\nopen({str(late)!r}, 'w').close()")
        wrap = self.put("tests/wrap.py", "import subprocess, sys\nsubprocess.run([sys.executable, *sys.argv[1:]])")
        (self.root / "logs").mkdir()
        e.check(["-B", str(wrap), str(wrap.with_name("child.py"))], self.root, seconds=1)
        row = json.loads((self.root / "results.jsonl").read_text(encoding="utf-8"))
        self.assertEqual(row["detail"], e.TIMEOUT)
        time.sleep(4)
        self.assertFalse(late.exists(), "the test went on after the check was stopped")

    def without(self, changed, unchanged, says="pass"):
        """Run a list with the changed command, and on a failure with the unchanged one.

        `says` is what the check does before it ends; `found` there is `new` or `old`."""
        cli, base = self.root / "libraries/cli", self.root / "base/cli"
        base.parent.mkdir(exist_ok=True)
        base.write_text(CLI, encoding="utf-8")
        base.chmod(0o755)
        # Fails with each command that the two sets name.
        self.put("tests/web.py", f"import os, sys, tempfile, time\n"
                                 f"found = 'new' if '/libraries/cli' in sys.argv[1] else 'old'\n"
                                 f"print('KS_TYPE')\n{says}\nsys.exit(3 if found in {sorted(changed | unchanged)!r} else 0)")
        self.put(e.SERVICES, 'python3 -B tests/web.py "$1"\n')
        output, built = self.root / "output", []
        argv = ["run", "--libraries", str(self.root / "libraries"), "--kscript", str(cli), "--catalog", str(cli),
                "--output", str(output), "--service", str(self.root / "service"), "--base", str(base.parent)]
        with mock.patch.object(e, "build", lambda folder: built.append(folder) or folder / "cli"), \
                mock.patch.dict(os.environ, {"PATH": "/usr/bin:/bin:/usr/local/bin"}, clear=True), \
                contextlib.redirect_stdout(io.StringIO()):
            code = e.main(argv)
        rows = json.loads((output / "ecosystem.json").read_text(encoding="utf-8"))["results"]
        web = next(row for row in rows if row["check"] == "tests/web.py")
        return code, web["status"], web.get("excused", False), built

    def test_a_check_that_also_fails_without_the_change_does_not_stop_it(self):
        code, status, excused, built = self.without({"new"}, {"old"})
        self.assertEqual((code, status, excused, len(built)), (0, e.FAIL, True, 1))

    def test_a_check_that_only_the_change_fails_stops_it(self):
        code, status, excused, _ = self.without({"new"}, set())
        self.assertEqual((code, status, excused), (1, e.FAIL, False))

    def test_a_failure_for_another_reason_is_not_excused(self):
        # The same code and exit status, but the second run failed for its own reason.
        code, status, excused, _ = self.without(
            {"new"}, {"old"}, "print({'new': 'AssertionError: no row', 'old': 'could not resolve host'}[found])")
        self.assertEqual((code, status, excused), (1, e.FAIL, False))

    def test_what_differs_between_two_runs_does_not_make_the_reason_differ(self):
        # The command, the folder of the libraries, a temporary folder, a time and a port.
        code, status, excused, _ = self.without(
            {"new"}, {"old"}, "print(sys.argv[1], os.getcwd(), tempfile.mkdtemp(), time.time(), 'port', "
                              "40000 if found == 'new' else 50000, 'in', 1.5 if found == 'new' else 2.25, 's')")
        self.assertEqual((code, status, excused), (0, e.FAIL, True))

    def test_the_run_without_the_change_starts_from_clean_libraries(self):
        # What the first run leaves behind must not make the second one fail too.
        cli, base = self.root / "libraries/cli", self.root / "base/cli"
        base.parent.mkdir()
        base.write_text(CLI, encoding="utf-8")
        base.chmod(0o755)
        self.put(e.SERVICES, 'python3 -B tests/leftover.py\n')
        self.put("tests/leftover.py", "from pathlib import Path\nimport os, sys\n"
                                      "found = Path('left').exists()\nPath('left').touch()\n"
                                      "with Path(os.environ['ECOSYSTEM_OUTPUT'], 'found').open('a') as file: print(found, file=file)\nsys.exit(3)")
        argv = ["run", "--libraries", str(self.root / "libraries"), "--kscript", str(cli), "--catalog", str(cli),
                "--output", str(self.root / "output"), "--service", str(self.root / "service"), "--base", str(base.parent)]
        with mock.patch.object(e, "build", lambda folder: folder / "cli"), \
                mock.patch.dict(os.environ, {"PATH": "/usr/bin:/bin:/usr/local/bin"}, clear=True), \
                contextlib.redirect_stdout(io.StringIO()):
            e.main(argv)
        # Only its repeat, in the same run, sees what it left.
        self.assertEqual((self.root / "output/base/found").read_text(encoding="utf-8").split()[0], "False")

    def test_nothing_is_built_while_every_check_passes(self):
        code, status, _, built = self.without(set(), set())
        self.assertEqual((code, status, built), (0, e.PASS, []))


class Excuses(unittest.TestCase):
    def row(self, code="KS_TYPE", detail="exit 1", cases=None, check="tests/web.py"):
        row = {**e.result("tests/web", "test", check, e.FAIL, code, detail), "said": "same output"}
        return row if cases is None else {**row, "cases": cases}

    def excused(self, now, before):
        e.excuse([now], [before])
        return now.get("excused", False)

    def test_only_the_same_failure_is_excused(self):
        self.assertTrue(self.excused(self.row(), self.row()))
        for other in (self.row(code="KS_FIELD"), self.row(detail=e.TIMEOUT), self.row(check="tests/io.py"),
                      {**self.row(), "status": e.PASS}, {**self.row(), "said": "other output"}):
            self.assertFalse(self.excused(self.row(), other), other)

    def test_a_failure_that_said_nothing_is_not_excused(self):
        silent = {**self.row(), "said": None}
        self.assertFalse(self.excused(dict(silent), dict(silent)))

    def group(self, *cases):
        found = e.library_results(output(*(case("libraries/kscript-a/a.kscript", name, False, code)
                                           for name, code in cases)), 1)
        return found[0]

    def test_each_case_is_excused_by_its_name_and_code(self):
        before = self.group(("one", "KS_TYPE"), ("two", "KS_FIELD"))
        self.assertTrue(self.excused(self.group(("two", "KS_FIELD")), before))
        for cases in ([("one", "KS_TYPE"), ("three", "KS_TYPE")], [("one", "KS_TYPE"), ("two", "KS_TYPE")]):
            self.assertFalse(self.excused(self.group(*cases), before), cases)

    def test_a_list_that_ends_early_is_never_excused(self):
        for check in (e.PACKAGES, e.SERVICES):
            self.assertFalse(self.excused(self.row(check=check), self.row(check=check)), check)

    def test_the_report_keeps_the_two_apart(self):
        rows = [{**self.row(), "excused": True}]
        self.assertEqual(e.blocking(rows), [])
        self.assertEqual([line.split()[0] for line in e.annotations(rows)], ["::warning"])
        self.assertNotIn("|---|", e.markdown(rows, {}))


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

    def test_a_slow_check_is_a_warning_and_the_slowest_come_first(self):
        rows = [e.result("tests/a", "test", f"check {n}", e.PASS, seconds=n * 20) for n in range(12)]
        self.assertEqual([r["check"] for r in e.slowest(rows)], [f"check {n}" for n in range(11, 1, -1)])
        warned = e.annotations(rows)
        self.assertEqual([line.split()[0] for line in warned], ["::warning"] * sum(r["seconds"] > e.SLOW for r in rows))

    def test_cells_cannot_break_the_table(self):
        self.assertNotIn("\n", e.cell("a|b\nc"))
        self.assertNotIn("|", e.cell("a|b").replace("\\|", ""))

    def test_one_annotation_per_broken_subject(self):
        self.assertEqual(len(e.annotations(self.ROWS)), 1)


if __name__ == "__main__":
    unittest.main()
