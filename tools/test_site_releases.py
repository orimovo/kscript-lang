"""site_releases.py: GitHub's release list becomes checked plain files for the site."""
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest import mock

TOOL = Path(__file__).resolve().parent / "site_releases.py"
sys.path.insert(0, str(TOOL.parent))
import site_releases  # noqa: E402


def release(tag, assets=(), body="Notes", **extra):
    return {"tag_name": tag, "published_at": "2026-12-16T20:23:14Z", "prerelease": True, "body": body,
            "assets": [{"name": name, "size": 3_000_000} for name in assets], **extra}


class Convert(unittest.TestCase):
    def convert(self, releases):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        output = Path(folder.name)
        site_releases.convert(releases, output)
        return output

    def test_releases_are_listed_newest_first_with_their_files_and_notes(self):
        output = self.convert([release("v0.2.0"), release("v0.10.0", ["kscript-setup-linux-x64-dev", "SHA256SUMS"]), release("v0.9.0")])
        rows = (output / "releases.txt").read_text().splitlines()
        self.assertEqual([row.split("|")[0] for row in rows], ["0.10.0", "0.9.0", "0.2.0"])
        self.assertEqual(rows[0].split("|")[1:], ["2026-12-16", "December 16, 2026", "1"])
        files = (output / "files-0.10.0.txt").read_text().splitlines()
        self.assertEqual([line.split("|")[1] for line in files], ["kscript-setup-linux-x64-dev", "SHA256SUMS"])
        self.assertTrue((output / "notes-0.9.0.md").is_file())

    def test_tags_names_and_notes_from_outside_are_checked(self):
        output = self.convert([
            release("main"), release("v1.2"), release("v1.0.0", draft=True),
            release("v3.0.0", ["../evil", "has space", "ok-file.zip", "kscript-runtime-x"],
                    body="## Heading\n* item\nBy @someone in https://github.com/orimovo/kscript-lang/pull/12\x00" + "x" * 20000)])
        self.assertEqual([row.split("|")[0] for row in (output / "releases.txt").read_text().splitlines()], ["3.0.0"])
        names = [line.split("|")[1] for line in (output / "files-3.0.0.txt").read_text().splitlines()]
        self.assertEqual(names, ["ok-file.zip"])
        notes = (output / "notes-3.0.0.md").read_text()
        self.assertLessEqual(len(notes), site_releases.NOTES_LIMIT + 1)
        self.assertNotIn("\x00", notes)
        self.assertTrue(notes.startswith("### Heading"))
        self.assertIn("\n- item", notes)

    def test_the_earlier_releases_stay_out_of_the_latest_list(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        output = Path(folder.name)
        older = release("v0.71.0", ["SHA256SUMS"], published_at="2026-12-14T00:00:00Z")
        site_releases.convert([release("v0.2.0")], output, [older, release("v9.0.0", draft=True)])
        self.assertEqual([row.split("|")[0] for row in (output / "releases.txt").read_text().splitlines()], ["0.2.0"])
        self.assertEqual([row.split("|")[0] for row in (output / "earlier.txt").read_text().splitlines()], ["0.71.0"])
        self.assertTrue((output / "files-cs-0.71.0.txt").is_file())
        history = json.loads((output / "releases.json").read_text())
        self.assertEqual([entry["version"] for entry in history], ["0.2.0", "0.71.0"])
        self.assertEqual(history[1]["files"][0]["url"],
                         f"https://github.com/{site_releases.EARLIER}/releases/download/v0.71.0/SHA256SUMS")

    def answers(self, missing):
        def run(command, **_):
            gone = f"repos/{missing}/releases" in command[2]
            return subprocess.CompletedProcess(command, int(gone), "" if gone else json.dumps([[release("v0.2.0")]]), "Not Found" if gone else "")
        return mock.patch.object(site_releases.subprocess, "run", run)

    def test_the_csharp_repository_may_be_gone_but_not_this_one(self):
        with self.answers(site_releases.EARLIER):
            releases, earlier = site_releases.fetch_all()
        self.assertEqual(([r["tag_name"] for r in releases], earlier), (["v0.2.0"], []))
        with self.answers(site_releases.REPO), self.assertRaises(site_releases.ListError):
            site_releases.fetch_all()

    def test_the_command_needs_one_source(self):
        done = subprocess.run([sys.executable, "-B", str(TOOL), "--output", "x"], capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0)


if __name__ == "__main__":
    unittest.main()
