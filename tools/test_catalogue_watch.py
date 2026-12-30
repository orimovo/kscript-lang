import json
import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"


@unittest.skipIf(os.name == "nt", "the step runs under bash on Linux")
class Watch(unittest.TestCase):
    def step(self, ended, handled):
        """Run the watch step with `gh` as a stub, and give what it started."""
        script = textwrap.dedent((WORKFLOWS / "catalogue-watch.yml").read_text(encoding="utf-8").split("run: |\n")[1])
        stub = f"""gh() {{
          case "$1 $2" in
            "api --paginate") echo catalog/2.1 ;;
            "api "*) echo "{ended}" ;;
            "run list") printf '%s\\n' {" ".join(f"'Catalogue compatibility results for {run}'" for run in handled)} ;;
            "workflow run") echo "$3 ${{@: -1}}" >> started ;;
            "release view") echo 2026-01-01T00:00:00Z ;;
          esac
        }}
        python3() {{ if [[ "$3" == check ]]; then echo "catalog/2.1 digest"; else echo catalog/2.1; fi; }}
        """
        with tempfile.TemporaryDirectory() as folder:
            subprocess.run(["bash", "-c", stub + script], cwd=folder, env={**os.environ, "GH_REPO": "o/r"}, check=True, timeout=30)
            started = Path(folder) / "started"
            return started.read_text().splitlines() if started.exists() else []

    def test_an_ended_run_of_the_bot_gets_its_results_once(self):
        results = ["compatibility-publish.yml run_id=42"]
        self.assertEqual(self.step("42", []), results)
        self.assertEqual(self.step("42", [41, 420]), results)
        self.assertEqual(self.step("42", [42]), [])
        self.assertEqual(self.step("", []), [])

    def test_catalogues_are_found_among_any_number_of_other_releases(self):
        for name in ("cut-release.yml", "compatibility.yml", "catalogue-watch.yml"):
            with self.subTest(name):
                text = (WORKFLOWS / name).read_text(encoding="utf-8")
                self.assertNotIn("release list --repo orimovo/kscript-libraries", text)
                lines = text.split('gh api --paginate "repos/orimovo/kscript-libraries/releases?per_page=100"')
                self.assertEqual(len(lines), 2)
                query = re.search(r"--jq '([^']+)'", lines[1])[1]
                releases = [dict(tag_name=f"pkg/kscript-http/0.{n}.0", draft=False) for n in range(150)]
                releases += [dict(tag_name="catalog/3.1", draft=True), dict(tag_name="catalog/2.1", draft=False),
                             dict(tag_name="v1.0.0", draft=False)]
                if shutil.which("jq"):
                    found = subprocess.run(["jq", "-r", query], input=json.dumps(releases), capture_output=True,
                                           text=True, check=True, timeout=30).stdout.split()
                    self.assertEqual(found, ["catalog/2.1"])

    def test_only_a_finished_run_of_compatibility_on_main_is_taken(self):
        published = (WORKFLOWS / "compatibility-publish.yml").read_text(encoding="utf-8")
        pick = published.split("\n  newest:\n")[1].split("\n  report:\n")[0]
        for condition in ('.path == ".github/workflows/compatibility.yml"', '.head_branch == "main"',
                          ".head_repository.full_name == $repo", '.status == "completed"', '[[ "$RUN_ID" =~ ^[0-9]+$ ]]'):
            self.assertIn(condition, pick)

    def test_the_site_is_locked_again_without_a_right_to_write(self):
        cut = (WORKFLOWS / "cut-release.yml").read_text(encoding="utf-8")
        job = cut.split("\n  catalogue:\n")[1].split("\n  plan:\n")[0]
        self.assertNotIn(": write", job)
        self.assertIn("persist-credentials: false", job)
        relock = job.split("      - name: Lock the site again")[1].split("\n      - ")[0]
        self.assertIn("docs_site.refresh_lock", relock)
        self.assertNotIn("GH_TOKEN", relock)
        # The pin is kept before anything is built.
        self.assertLess(job.index('cp catalogue.json "$RUNNER_TEMP/pin/"'), job.index("cargo build"))

    def test_no_job_of_a_cut_unpacks_an_artifact_into_the_checkout(self):
        cut = (WORKFLOWS / "cut-release.yml").read_text(encoding="utf-8")
        downloads = cut.split("actions/download-artifact@")[1:]
        self.assertTrue(downloads)
        for step in downloads:
            self.assertEqual(re.findall(r"^          path: (.*)$", step.split("\n      - ")[0], re.M), ["${{ runner.temp }}/pin"])
        # Both jobs that take the pin copy these two files and no other.
        self.assertIn("      - *pin\n      - *place\n", cut.split("\n  stage:\n")[1])
        self.assertIn("      - &place\n", cut.split("\n  plan:\n")[1].split("\n  stage:\n")[0])
        self.assertIn('cp "$RUNNER_TEMP/pin/catalogue.json" catalogue.json\n'
                      '          cp "$RUNNER_TEMP/pin/site/kscript.lock" site/kscript.lock\n', cut)


if __name__ == "__main__":
    unittest.main()
