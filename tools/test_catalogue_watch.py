import os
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
            "api "*) echo "{ended}" ;;
            "run list") printf '%s\\n' {" ".join(f"'Catalogue compatibility results for {run}'" for run in handled)} ;;
            "workflow run") echo "$3 ${{@: -1}}" >> started ;;
            "release list") echo catalog/2.1 ;;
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

    def test_only_a_finished_run_of_compatibility_on_main_is_taken(self):
        published = (WORKFLOWS / "compatibility-publish.yml").read_text(encoding="utf-8")
        pick = published.split("\n  newest:\n")[1].split("\n  relock:\n")[0]
        for condition in ('.path == ".github/workflows/compatibility.yml"', '.head_branch == "main"',
                          ".head_repository.full_name == $repo", '.status == "completed"', '[[ "$RUN_ID" =~ ^[0-9]+$ ]]'):
            self.assertIn(condition, pick)

    def test_the_site_is_locked_again_without_a_right_to_write(self):
        published = (WORKFLOWS / "compatibility-publish.yml").read_text(encoding="utf-8")
        relock = published.split("\n  relock:\n")[1].split("\n  report:\n")[0]
        self.assertIn("    permissions:\n      contents: read\n    env:", relock)
        self.assertNotIn(": write", relock)
        self.assertNotIn("GH_TOKEN", relock)
        self.assertIn("git add catalogue.json site/kscript.lock", published.split("\n  raise:\n")[1])


if __name__ == "__main__":
    unittest.main()
