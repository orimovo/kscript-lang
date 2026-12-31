"""Run the release transaction against an isolated Git repo and a fake GitHub CLI."""
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest
import zipfile

from test_cut_release import fixture, SHA, TAG

TOOLS = Path(__file__).resolve().parent
FAKE_GH = r'''#!/usr/bin/env bash
set -eu
echo "$*" >> "$RUNNER_TEMP/calls"
case "$*" in
    "api repos/test/lang/git/ref/heads/main "*)
        if [[ $FAULT = early || ( $FAULT = stale && -f "$RUNNER_TEMP/upload" ) ]]; then echo changed; else echo "$GITHUB_SHA"; fi ;;
    "api repos/test/lang/git/ref/heads/release/"*)
        if [[ $FAULT = branch && -f "$RUNNER_TEMP/upload" ]]; then echo changed; else echo "$CANDIDATE"; fi ;;
    "api repos/test/lang/git/refs -f ref=refs/tags/"*)
        [[ $FAULT != existing ]] || exit 1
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
    "pr create --repo test/lang --base main --head release/kscript-41-1 "*)
        [[ $FAULT != refused ]] || exit 1
        echo https://example.org/pull/1 ;;
    *) echo "unexpected gh call $*" >&2; exit 1 ;;
esac
'''


class ReleaseWorkflowTests(unittest.TestCase):
    def test_publish_requires_candidate_ci_and_compatibility(self):
        workflow = (TOOLS.parent / ".github/workflows/release.yml").read_text()
        publish = workflow.split("\n  publish:\n")[1].split("\n    steps:\n")[0]
        self.assertIn("needs: [package, package-macos, compatibility, candidate_ci]", publish)
        for gate in ("needs.package.result == 'success'", "needs.package-macos.result == 'success'",
                     "needs.compatibility.result == 'success'",
                     "(inputs.candidate == '' || needs.candidate_ci.result == 'success')"):
            self.assertIn(gate, publish)
        self.assertNotIn("||", publish.replace("(inputs.candidate == '' ||", ""))

    def test_a_release_without_a_publisher_key_stops_before_any_build(self):
        release = (TOOLS.parent / ".github/workflows/release.yml").read_text()
        jobs = dict(re.findall(r"(?ms)^  ([a-z_-]+):\n(.*?)(?=^  [a-z_-]+:\n|\Z)", release.split("\njobs:\n")[1]))
        for name in ("candidate_ci", "compatibility"):
            self.assertIn("    needs: publisher\n", jobs[name])
        for name in ("package", "macos-binaries"):
            self.assertIn("    needs: compatibility\n", jobs[name])
        step = jobs["publisher"].split("      - name: Require the publisher key\n")[1].split("\n      - ")[0]
        script = textwrap.dedent(step.split("        run: |\n")[1])
        for key, allowed in (("ab" * 32, True), ("", False), ("ab" * 31, False), ("AB" * 32, False),
                             ("ab" * 32 + "\n", False), ("zz" * 32, False)):
            with self.subTest(key=key):
                run = subprocess.run(["bash", "-e", "-c", script], capture_output=True,
                                     env=os.environ | {"KSCRIPT_CATALOGUE_PUBLIC_KEY": key})
                self.assertEqual(run.returncode == 0, allowed)

    def test_every_released_developer_cli_carries_the_publisher_key(self):
        release = (TOOLS.parent / ".github/workflows/release.yml").read_text()
        # An empty key matches every file, so each check also asks for a value.
        checks = re.findall(r'test -n "\$KEY" && grep -qaF "\$KEY" (\S+)', release)
        self.assertEqual(checks, ["target/release/kscript${{", "macos/dev/kscript"])
        self.assertNotIn("test -z", release.split("\n  publish:\n")[0])
        setting = "KSCRIPT_CATALOGUE_PUBLIC_KEY: ${{ vars.KSCRIPT_CATALOGUE_PUBLIC_KEY }}\n"
        for step in release.split("\n      - ")[1:]:
            if "ide,fast-build" in step or "tools/catalogue.py fetch --output target" in step:
                self.assertIn(setting, step)

    def test_only_one_job_may_start_the_docs_workflow_on_the_new_tag(self):
        workflows = TOOLS.parent / ".github/workflows"
        writers = {path.name: path.read_text().count("actions: write") for path in workflows.glob("*.yml") if "actions: write" in path.read_text()}
        self.assertEqual(writers.pop("cut-release.yml"), 1)
        self.assertNotIn("release.yml", writers)
        self.assertNotIn("docs.yml", writers)
        job = (workflows / "cut-release.yml").read_text().split("\n  docs:\n")[1]
        self.assertEqual(re.findall(r"^      ([a-z-]+: \w+)$", job.split("steps:")[0], re.M), ["actions: write"])
        self.assertIn("needs: [plan, release]", job)
        self.assertIn('gh workflow run docs.yml --ref "v$VERSION"', job)
        docs = (workflows / "docs.yml").read_text()
        self.assertIn("\n  workflow_dispatch:\n", docs)
        # Every job and step that takes a dispatched run takes it on a release tag only.
        for line in docs.splitlines():
            if "github.event_name" in line and "workflow_dispatch" in line:
                self.assertIn("startsWith(github.ref, 'refs/tags/v')", line)

    def test_the_catalogue_watch_warns_and_moves_no_pin(self):
        workflows = TOOLS.parent / ".github/workflows"
        published = (workflows / "compatibility-publish.yml").read_text(encoding="utf-8")
        for absent in ("contents: write", "pull-requests: write", "gh pr create", "catalogue.py pin"):
            self.assertNotIn(absent, published)
        pick = published.split("\n  newest:\n")[1].split("\n  report:\n")[0]
        self.assertNotIn("release list", pick)
        self.assertIn('gh run download "$RUN_ID" --name tested-catalogue', pick)
        tested = (workflows / "compatibility.yml").read_text(encoding="utf-8")
        self.assertIn("          name: tested-catalogue\n", tested)
        watch = (workflows / "catalogue-watch.yml").read_text(encoding="utf-8")
        self.assertNotIn("secrets.", watch)
        self.assertIn("gh workflow run compatibility.yml --ref main -f catalogue_only=true", watch)

    def test_a_cut_release_pins_the_newest_signed_catalogue_before_it_plans(self):
        workflows = TOOLS.parent / ".github/workflows"
        cut = (workflows / "cut-release.yml").read_text(encoding="utf-8")
        job = cut.split("\n  catalogue:\n")[1].split("\n  plan:\n")[0]
        self.assertIn("python3 -B tools/catalogue.py release $tags", job)
        self.assertIn("KSCRIPT_CATALOGUE_PUBLIC_KEY: ${{ vars.KSCRIPT_CATALOGUE_PUBLIC_KEY }}", job)
        self.assertNotIn("contents: write", job)
        self.assertIn("    needs: catalogue\n", cut.split("\n  plan:\n")[1])
        self.assertIn("    needs: [catalogue, plan]\n", cut.split("\n  stage:\n")[1])
        self.assertIn("install.ps1 catalogue.json site/kscript.lock site/deploy\n", cut.split("\n  stage:\n")[1])
        release = (workflows / "release.yml").read_text(encoding="utf-8")
        tested = release.split("\n  compatibility:\n")[1].split("\n  package:\n")[0]
        self.assertIn("ref: ${{ inputs.candidate || github.sha }}", tested)
        self.assertIn("pinned-only: true", tested)

    def test_publish_compares_every_platform_digest_before_publishing(self):
        text = (TOOLS.parent / ".github/workflows/release.yml").read_text(encoding="utf-8")
        built = text[text.index("\n  package:"):text.index("\n  macos-binaries:")]
        platforms = re.findall(r"platform: ([a-z0-9-]+) }", built)
        publish = text[text.index("\n  publish:"):]
        for platform in platforms:
            self.assertIn(f"needs.package.outputs.{platform} }}}}", publish)
        self.assertIn("needs.package-macos.outputs.macos-arm64 }}", publish)
        self.assertLess(publish.index("sha256sum --strict --check"), publish.index("tools/publish_release.sh"))

    def test_the_macos_binaries_are_compared_before_they_are_packaged(self):
        text = (TOOLS.parent / ".github/workflows/release.yml").read_text(encoding="utf-8")
        job = text[text.index("\n  package-macos:"):text.index("\n  publish:")]
        self.assertIn("needs.macos-binaries.outputs.files }}", job)
        self.assertLess(job.index("--strict --check"), job.index("chmod +x"))

    def test_publish_downloads_every_built_artifact_by_name(self):
        text = (TOOLS.parent / ".github/workflows/release.yml").read_text(encoding="utf-8")
        built = text[text.index("\n  package:"):text.index("\n  package-macos:")]
        systems = re.search(r"os: \[([^\]]+)\]", built)[1].split(", ") + ["macos-15"]
        publish = text[text.index("\n  publish:"):]
        self.assertNotIn("pattern:", publish)
        self.assertEqual(re.findall(r"name: kscript-(\S+)", publish), systems)

    def test_ci_and_release_artifacts_never_share_a_name(self):
        # A release runs ci.yml, and with it tests.yml, inside its own run, where
        # a name is used once.
        def uploads(name):
            text = (TOOLS.parent / ".github/workflows" / name).read_text()
            names = re.findall(r"upload-artifact@.*\n(?:.*\n)??        with:\n          name: ([^\n]+)", text)
            return {name.split(" #", 1)[0].strip() for name in names}
        tests, release = uploads("tests.yml"), uploads("release.yml")
        ci = set().union(*(uploads(file) for file in ("ci.yml", "ci-package-x64.yml", "ci-package-arm64.yml",
                                                       "ci-package-macos.yml", "ci-benchmarks.yml")))
        self.assertIn("example-comparison", tests)
        self.assertFalse(tests & (ci | release))
        self.assertIn("macos-binaries-${{ matrix.profile }}", ci)
        for profile in ("prod", "dev"):
            self.assertNotIn(f"macos-binaries-{profile}", tests | release)
        self.assertIn("release-macos-binaries", release)
        self.assertFalse(ci & release)

    def test_linux_releases_are_built_and_tested_on_debian_12(self):
        workflows = TOOLS.parent / ".github/workflows"
        release = (workflows / "release.yml").read_text().split("\n  package:\n")[1].split("\n  macos-binaries:\n")[0]
        for job in (release, (workflows / "ci-package-x64.yml").read_text(),
                    (workflows / "ci-package-arm64.yml").read_text()):
            built = [line for line in job.splitlines() if "cargo build" in line or "tools/dist.py" in line]
            self.assertTrue(built)
            for line in built:
                self.assertRegex(line, r"(\$BUILD|\$\{\{ env\.BUILD \}\}|bash tools/debian12\.sh) ")
            self.assertIn("bash tests/installer/debian12.sh dist", job)
        for script in ("tools/debian12.sh", "tests/installer/debian12.sh"):
            self.assertRegex((TOOLS.parent / script).read_text(), r"image=\S+@sha256:[0-9a-f]{64}\n")

    def test_candidate_ci_is_granted_what_ci_asks_for(self):
        # Asking for more than the caller grants is a startup_failure with no jobs.
        workflows = TOOLS.parent / ".github/workflows"
        release = (workflows / "release.yml").read_text()
        caller = release.split("\n  candidate_ci:\n")[1].split("\n\n")[0]
        asked = re.findall(r"^      ([a-z-]+: (?:read|write))$", (workflows / "ci.yml").read_text(), re.M)
        self.assertTrue(asked)
        for permission in asked:
            self.assertIn(f"      {permission}", caller)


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
        for tool in ("cut_release.py", "catalogue.py"):
            shutil.copyfile(TOOLS / tool, self.root / "tools" / tool)
        (self.root / "site").mkdir()
        (self.root / "site/kscript.lock").write_text("{}")
        for path, value in fixture("1.9.8").items():
            (self.root / path).write_text(value)
        (self.root / "catalogue.json").write_text(f'{{"tag": "{TAG}", "sha256": "{SHA}"}}')
        self.git("init", "-b", "main")
        self.git("add", "tools", "image", "site", "Cargo.toml", "Cargo.lock", "install.sh", "install.ps1",
                 "catalogue.json")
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
                        if profile == "dev":
                            archive.writestr("kscript-ide.vsix", "extension")
                    ext = ".exe" if os_name == "windows" else ""
                    (self.root / f"dist/kscript-setup-{suffix}{ext}").write_text("setup")
                (self.root / f"dist/kscript-runtime-{os_name}-{arch}").write_text("runtime")

    def git(self, *args):
        return subprocess.check_output(["git", "-c", "user.name=test", "-c", "user.email=t@example.org",
                                        *args], cwd=self.root, env=self.env, text=True).strip()

    def publish(self, fault="", manual=False, renew=None):
        self.env.update(FAULT=fault, CANDIDATE="", BRANCH="")
        if not manual:
            branch = "release/kscript-41-1"
            self.git("switch", "--quiet", "-c", branch)
            for path, value in fixture("1.9.9").items():
                (self.root / path).write_text(value)
            if fault == "unrelated":
                (self.root / "install.sh").write_text("echo injected\n    version=1.9.9\n")
            if renew:
                renew()
            self.git("commit", "-am", "version")
            self.env.update(CANDIDATE=self.git("rev-parse", "HEAD"), BRANCH=branch)
            self.git("switch", "--quiet", "main")
        result = subprocess.run(["bash", TOOLS / "publish_release.sh"], env=self.env,
                                cwd=self.root, text=True, capture_output=True, timeout=15)
        self.assertEqual(result.returncode == 0, not fault, result.stdout + result.stderr)
        calls = (self.root / "calls").read_text()
        self.assertNotIn("PATCH", calls)
        if fault and fault not in ("branch", "refused"):
            self.assertNotIn("pr create", calls)
            if fault != "download":
                self.assertNotIn("release edit", calls)
        return calls

    def test_verified_candidate_opens_one_pull_request_and_keeps_its_branch(self):
        workflow = (TOOLS.parent / ".github/workflows/cut-release.yml").read_text()
        # The organisation enforces a branch prefix. Exercise that same name below.
        self.assertIn('branch="release/kscript-$GITHUB_RUN_ID-$GITHUB_RUN_ATTEMPT"', workflow)
        calls = self.publish()
        self.assertIn("ref=refs/tags/v1.9.9 -f sha=" + self.env["CANDIDATE"], calls)
        self.assertLess(calls.index("release download"), calls.index("pr create"))
        self.assertEqual(calls.count("pr create"), 1)
        self.assertEqual(self.git("rev-parse", self.env["BRANCH"]), self.env["CANDIDATE"])
        self.assertEqual(self.git("rev-parse", "main"), self.env["GITHUB_SHA"])
        # A called workflow cannot exceed the permissions its caller grants.
        for name in ("cut-release.yml", "release.yml"):
            self.assertIn("pull-requests: write", (TOOLS.parent / ".github/workflows" / name).read_text())

    def test_a_setup_that_installed_updaters_refuse_stops_the_release(self):
        setup = self.root / "dist/kscript-setup-windows-arm64-dev.exe"
        setup.write_bytes(b"x" * (32 << 20))
        self.publish()
        self.git("branch", "-D", "--quiet", self.env["BRANCH"])
        (self.root / "calls").unlink()
        setup.write_bytes(b"x" * ((32 << 20) + 1))
        # Refused before anything reaches GitHub.
        self.env.update(CANDIDATE="", BRANCH="")
        # What the run before made in dist.
        for made in ("SHA256SUMS", "kscript-ide.vsix"):
            (self.root / "dist" / made).unlink()
        result = subprocess.run(["bash", TOOLS / "publish_release.sh"], env=self.env, cwd=self.root,
                                text=True, capture_output=True, timeout=15)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("kscript-setup-windows-arm64-dev.exe is above 32 MiB", result.stderr)
        self.assertFalse((self.root / "calls").exists())

    def test_a_release_commit_counts_before_it_is_merged_and_nothing_else_does(self):
        self.publish()
        self.git("reset", "--quiet", "--hard")
        self.git("update-ref", "refs/remotes/origin/main", "main")
        def released(tag, commit):
            self.git("tag", "--force", tag, commit)
            self.git("switch", "--quiet", "--detach", commit)
            result = subprocess.run(["bash", TOOLS / "require_released_commit.sh", tag], cwd=self.root, env=self.env,
                                    text=True, capture_output=True).returncode == 0
            self.assertEqual(self.git("worktree", "list").count("\n"), 0)
            return result
        candidate = self.env["CANDIDATE"]
        self.assertTrue(released("v1.9.9", candidate))
        self.assertTrue(released("v1.9.8", "main"))
        self.assertFalse(released("v9.9.9", "main"))
        self.assertFalse(released("v2.0.0", candidate))  # another version than its commit
        self.assertFalse(released("latest", candidate))
        self.git("switch", "--quiet", "--detach", candidate)
        self.git("commit", "--quiet", "--allow-empty", "-m", "on top of the release")
        self.assertFalse(released("v1.9.9", self.git("rev-parse", "HEAD")))
        self.git("switch", "--quiet", "--detach", candidate)
        (self.root / "install.sh").write_text((self.root / "install.sh").read_text() + "echo extra\n")
        self.git("commit", "--quiet", "--amend", "-am", "Release v1.9.9")
        self.assertFalse(released("v1.9.9", self.git("rev-parse", "HEAD")))

    def test_a_release_commit_may_raise_the_catalogue_and_never_lower_it(self):
        def release(tag):
            self.git("switch", "--quiet", "--detach", "main")
            (self.root / "catalogue.json").write_text(f'{{"tag": "{tag}", "sha256": "{"b" * 64}"}}')
            (self.root / "site/kscript.lock").write_text('{"new": true}')
            # The installers carry the pin of their release.
            files = subprocess.run([sys.executable, "-B", "tools/cut_release.py", "--version=1.9.9", "--write"],
                                   cwd=self.root, capture_output=True, text=True)
            self.assertEqual(files.returncode, 0, files.stderr)
            self.git("commit", "--quiet", "-am", "Release v1.9.9")
            self.git("tag", "--force", "v1.9.9", "HEAD")
            return subprocess.run(["bash", TOOLS / "require_released_commit.sh", "v1.9.9"], cwd=self.root,
                                  env=self.env, capture_output=True).returncode == 0
        self.git("update-ref", "refs/remotes/origin/main", "main")
        self.assertTrue(release("catalog/2.1"))
        self.assertFalse(release("catalog/0.9"))

    def deployment(self):
        """A main with a deployment lock, and a way to write it again."""
        folder = self.root / "site/deploy"
        folder.mkdir()
        entry = lambda name, sum_: {"manifest": {"name": name, "sha256": sum_, "version": None}, "sha256": sum_}
        def write(version, sum_, project, network):
            (folder / "kscript.json").write_text(json.dumps(
                {"dependencies": {"kscript/server": {"pin": {"version": version, "sourceSha256": sum_}}}}))
            (folder / "kscript.command-deploy.lock").write_text(json.dumps(
                {"files": {"environments.kscript": entry(None, project),
                           "libraries/kscript-server/src/index.kscript": entry("kscript/server", sum_)},
                 "registry": {"targets": [network]}}))
        write("0.7.3", "a", "a", "edge")
        self.git("add", "site/deploy")
        self.git("commit", "--quiet", "-m", "deploy")
        self.env["GITHUB_SHA"] = self.git("rev-parse", "HEAD")
        return write

    def test_publish_takes_a_renewed_server_of_the_deployment(self):
        write = self.deployment()
        self.publish(renew=lambda: write("0.7.4", "b", "a", "edge"))

    def test_publish_refuses_another_change_of_the_deployment(self):
        write = self.deployment()
        self.publish("unrelated-deploy", renew=lambda: write("0.7.4", "b", "a", "another"))

    def test_a_release_commit_may_renew_the_server_of_the_deployment_and_nothing_else_there(self):
        write = self.deployment()
        self.git("update-ref", "refs/remotes/origin/main", "main")
        def released(sum_, project, network):
            self.git("switch", "--quiet", "--detach", "main")
            write("0.7.4", sum_, project, network)
            files = subprocess.run([sys.executable, "-B", "tools/cut_release.py", "--version=1.9.9", "--write"],
                                   cwd=self.root, capture_output=True, text=True)
            self.assertEqual(files.returncode, 0, files.stderr)
            self.git("commit", "--quiet", "-am", "Release v1.9.9")
            self.git("tag", "--force", "v1.9.9", "HEAD")
            return subprocess.run(["bash", TOOLS / "require_released_commit.sh", "v1.9.9"], cwd=self.root,
                                  env=self.env, capture_output=True).returncode == 0
        self.assertTrue(released("b", "a", "edge"))
        # The environments are not the cut's to change, and neither is what they name.
        self.assertFalse(released("b", "c", "edge"))
        self.assertFalse(released("b", "a", "another"))

    def test_next_cut_waits_until_the_release_tag_is_on_main(self):
        self.publish()
        self.git("tag", "v1.9.9", self.env["CANDIDATE"])
        check = lambda: subprocess.run(["bash", TOOLS / "require_merged_releases.sh"], cwd=self.root,
                                       env=self.env, text=True, capture_output=True)
        self.assertEqual(check().returncode, 1)
        self.git("reset", "--quiet", "--hard")  # the publisher stages the version it verifies
        self.git("merge", "--no-ff", "-m", "release", self.env["CANDIDATE"])
        self.assertEqual(check().returncode, 0)

    def test_manual_release_opens_no_pull_request(self):
        calls = self.publish(manual=True)
        self.assertIn("ref=refs/tags/v1.9.8 -f sha=" + self.env["GITHUB_SHA"], calls)
        self.assertNotIn("pr create", calls)

    def test_publishes_the_editor_extension_with_its_checksum(self):
        self.assertIn("kscript-ide.vsix", self.publish().split("release create")[1].split("\n")[0])
        self.assertIn("  kscript-ide.vsix\n", (self.root / "dist/SHA256SUMS").read_text())

    def test_publishes_the_runtime_of_every_system_with_its_checksum(self):
        release = self.publish().split("release create")[1].split("\n")[0]
        sums = (self.root / "dist/SHA256SUMS").read_text()
        for system in ("linux", "macos", "windows"):
            for arch in ("x64", "arm64"):
                self.assertIn(f"kscript-runtime-{system}-{arch}", release)
                self.assertIn(f"  kscript-runtime-{system}-{arch}\n", sums)

    def test_rejects_a_release_without_a_runtime(self):
        (self.root / "dist/kscript-runtime-windows-arm64").rename(self.root / "dist/other")
        self.assertNotIn("refs/tags", self.publish("extension"))

    def test_rejects_archives_with_different_extensions(self):
        with zipfile.ZipFile(self.root / "dist/kscript-macos-arm64-dev.zip", "w") as archive:
            archive.writestr("kscript-ide.vsix", "another")
        self.assertNotIn("refs/tags", self.publish("extension"))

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

    def test_branch_moved_after_publication_opens_no_pull_request(self):
        calls = self.publish("branch")
        self.assertIn("release edit", calls)
        self.assertNotIn("pr create", calls)

    def test_refused_pull_request_fails_after_publication(self):
        calls = self.publish("refused")
        self.assertIn("release edit", calls)
        self.assertEqual(calls.count("pr create"), 1)

    def test_download_mismatch(self):
        self.publish("download")
