"""Run the release transaction against an isolated Git repo and a fake GitHub CLI."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

from test_cut_release import fixture

TOOLS = Path(__file__).resolve().parent
FAKE_GH = r'''#!/usr/bin/env bash
set -eu
echo "$*" >> "$RUNNER_TEMP/calls"
case "$*" in
    "api repos/test/lang/git/ref/heads/main "*)
        if [[ $FAULT = early || ( $FAULT = stale && -f "$RUNNER_TEMP/upload" ) ]]; then echo changed; else echo "$GITHUB_SHA"; fi ;;
    "api repos/test/lang/git/ref/heads/release/"*) echo "$CANDIDATE" ;;
    "api repos/test/lang/git/refs -f ref=refs/tags/"*)
        [[ $FAULT != existing ]]
        echo "${*: -1}" > "$RUNNER_TEMP/tag" ;;
    "api repos/test/lang/git/ref/tags/"*)
        if [[ $FAULT = moved ]]; then echo changed; else cut -d= -f2 "$RUNNER_TEMP/tag"; fi ;;
    "release create "*) touch "$RUNNER_TEMP/upload" ;;
    "release view "*) echo 42 ;;
    "api repos/test/lang/releases/42/assets?"*)
        sha256sum SHA256SUMS kscript-* | sed 's/^/sha256:/'
        if [[ $FAULT = digest ]]; then echo unexpected; fi ;;
    "release edit "*) ;;
    "release download "*)
        cp SHA256SUMS kscript-* "$5/"
        if [[ $FAULT = download ]]; then echo wrong > "$5/kscript-setup-linux-x64-dev"; fi ;;
    "api --method PATCH repos/test/lang/git/refs/heads/main -f sha=$CANDIDATE -F force=false") ;;
    *) echo "unexpected gh call $*" >&2; exit 1 ;;
esac
'''


@unittest.skipUnless(sys.platform.startswith("linux"), "Ubuntu publication job")
class PublishReleaseTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.env = dict(PATH=f"{self.root}:{os.environ['PATH']}", RUNNER_TEMP=str(self.root),
                        GITHUB_REPOSITORY="test/lang", GITHUB_REF="refs/heads/main", GITHUB_RUN_ID="41",
                        GITHUB_STEP_SUMMARY=str(self.root / "summary"), GIT_CONFIG_NOSYSTEM="1",
                        GIT_CONFIG_GLOBAL="/dev/null", HOME=str(self.root))
        (self.root / "gh").write_text(FAKE_GH)
        (self.root / "gh").chmod(0o755)
        (self.root / "tools").mkdir()
        (self.root / "image").mkdir()
        shutil.copyfile(TOOLS / "cut_release.py", self.root / "tools/cut_release.py")
        for path, value in fixture("1.9.8").items():
            (self.root / path).write_text(value)
        self.git("init", "-b", "main")
        self.git("add", "tools", "image", "Cargo.toml", "Cargo.lock", "install.sh", "install.ps1")
        self.git("commit", "-m", "base")
        self.env["GITHUB_SHA"] = self.git("rev-parse", "HEAD")
        self.git("remote", "add", "origin", str(self.root))
        (self.root / "dist").mkdir()
        for os_name in ("linux", "macos", "windows"):
            for arch in ("x64", "arm64"):
                for profile in ("dev", "prod"):
                    suffix = f"{os_name}-{arch}-{profile}"
                    with zipfile.ZipFile(self.root / f"dist/kscript-{suffix}.zip", "w") as archive:
                        archive.writestr("kscript", "example")
                    ext = ".exe" if os_name == "windows" else ""
                    (self.root / f"dist/kscript-setup-{suffix}{ext}").write_text("setup")

    def git(self, *args):
        return subprocess.check_output(["git", "-c", "user.name=test", "-c", "user.email=t@example.org",
                                        *args], cwd=self.root, env=self.env, text=True).strip()

    def publish(self, fault="", manual=False):
        self.env.update(FAULT=fault, CANDIDATE="", BRANCH="")
        if not manual:
            branch = "release/kscript-41-1"
            self.git("switch", "--quiet", "-c", branch)
            for path, value in fixture("1.9.9").items():
                (self.root / path).write_text(value)
            if fault == "unrelated":
                (self.root / "install.sh").write_text("echo injected\n    version=1.9.9\n")
            self.git("commit", "-am", "version")
            self.env.update(CANDIDATE=self.git("rev-parse", "HEAD"), BRANCH=branch)
            self.git("switch", "--quiet", "main")
        result = subprocess.run(["bash", TOOLS / "publish_release.sh"], env=self.env,
                                cwd=self.root, text=True, capture_output=True, timeout=15)
        self.assertEqual(result.returncode == 0, not fault, result.stdout + result.stderr)
        calls = (self.root / "calls").read_text()
        if fault:
            self.assertNotIn("PATCH", calls)
            if fault != "download":
                self.assertNotIn("release edit", calls)
        return calls

    def test_verified_candidate_promotes_once_and_removes_its_own_branch(self):
        workflow = (TOOLS.parent / ".github/workflows/cut-release.yml").read_text()
        # The organisation enforces a branch prefix. Exercise that same name below.
        self.assertIn('branch="release/kscript-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"', workflow)
        calls = self.publish()
        self.assertIn("ref=refs/tags/v1.9.9 -f sha=" + self.env["CANDIDATE"], calls)
        self.assertLess(calls.index("release download"), calls.index("PATCH"))
        self.assertEqual(calls.count("PATCH"), 1)
        self.assertEqual(self.git("branch", "--list", self.env["BRANCH"]), "")

    def test_manual_release_never_writes_main(self):
        calls = self.publish(manual=True)
        self.assertIn("ref=refs/tags/v1.9.8 -f sha=" + self.env["GITHUB_SHA"], calls)
        self.assertNotIn("PATCH", calls)

    def test_rejects_unrelated_candidate_edits(self):
        self.assertNotIn("refs/tags", self.publish("unrelated"))

    def test_existing_tag(self):
        self.assertNotIn("release create", self.publish("existing"))

    def test_moved_main_identifies_both_commits_and_requires_a_fresh_dispatch(self):
        guard = subprocess.run(["bash", TOOLS / "require_release_base.sh"], cwd=self.root,
                               env=dict(self.env, FAULT="early"), text=True, capture_output=True)
        self.assertEqual(guard.returncode, 1)
        self.assertIn("::error title=Release source changed::", guard.stdout)
        summary = (self.root / "summary").read_text()
        self.assertIn(f"from {self.env['GITHUB_SHA']} to changed", summary)
        self.assertIn("Run workflow on main", summary)
        self.assertNotIn("refs/tags", (self.root / "calls").read_text())

    def test_main_moved_during_upload(self):
        self.publish("stale")

    def test_tag_moved_during_upload(self):
        self.publish("moved")

    def test_draft_asset_mismatch(self):
        self.publish("digest")

    def test_download_mismatch(self):
        self.publish("download")
