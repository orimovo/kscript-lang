import json
import shlex
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

import tasks


@unittest.skipUnless(shutil.which("go"), "needs Go")
class TrialRecords(unittest.TestCase):
    def test_failed_and_repaired_trials_are_both_kept(self):
        # The fake agent does nothing first, then copies the reference answer.
        reference = tasks.TASKS / "checkout-fake/solution/solution.go"
        script = ("import pathlib, shutil\n"
                  "if pathlib.Path('feedback.txt').is_file():\n"
                  f"    shutil.copy({str(reference)!r}, 'solution.go')\n")
        with tempfile.TemporaryDirectory() as directory:
            only = Path(directory) / "tasks"
            shutil.copytree(tasks.TASKS / "checkout-fake", only / "checkout-fake")
            out = Path(directory) / "out.json"
            common = ["--kscript", sys.executable, "--tasks", str(only), "--language", "go",
                      "--agent", shlex.join([sys.executable, "-c", script])]
            for repairs, passed in ((0, False), (1, True)):
                out.unlink(missing_ok=True)
                tasks.main(["--model", "fake", "--trials", "1", "--repairs", str(repairs),
                            "--output", str(out), *common])
                record = json.loads(out.read_text())["trials"][0]
                self.assertEqual(record["passed"], passed)
                self.assertEqual([a["passed"] for a in record["attempts"]],
                                 [False] if not passed else [False, True])

    def test_a_cli_without_a_guide_records_no_quickstart_trials(self):
        with tempfile.TemporaryDirectory() as directory:
            out = Path(directory) / "out.json"
            # Python stands in for a CLI that has no `docs` command.
            with self.assertRaises(SystemExit):
                tasks.main(["--model", "fake", "--condition", "quickstart", "--kscript", sys.executable,
                            "--agent", "unused", "--output", str(out)])
            self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
