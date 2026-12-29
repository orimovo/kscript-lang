"""Profile compatibility, extraction and isolation checks for Scurry."""
import hashlib
import json
from pathlib import Path
import os
import re
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_profile as profile  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]


def scurry_latest(line, following):
    """Accept the action or the explicit tag checkout, never a branch fallback."""
    if re.fullmatch(r"\s*repository: orimovo/scurry", line):
        return bool(re.fullmatch(r"\s*ref: refs/tags/latest(?: #.*)?", following))
    return bool(re.fullmatch(r"\s*(?:- )?uses: orimovo/scurry(?:/[a-z-]+)?@latest(?: #.*)?", line))


class Profiles(unittest.TestCase):
    def test_closed_queue_push_is_separate_from_branch_wide_pr_cleanup(self):
        workflow = (ROOT / ".github/workflows/cancel-closed.yml").read_text(encoding="utf-8")
        self.assertIn("github.event.pull_request.head.repo.full_name == github.repository", workflow)
        self.assertIn("!startsWith(github.head_ref, 'mergify/merge-queue/')", workflow)
        self.assertNotIn("event=push", workflow)
        self.assertNotIn("actions/checkout", workflow)
        self.assertIn("pull-requests: read", workflow)
        queue = workflow.split("      - if: >-")[-1]
        for rule in ("github.event.pull_request.draft", "!github.event.pull_request.merged",
                     "github.event.pull_request.user.login == 'mergify[bot]'",
                     "startsWith(github.head_ref, 'mergify/merge-queue/')",
                     "uses: orimovo/scurry/cancel-queue@latest",
                     "workflow: ci.yml", "dry-run: 'false'"):
            self.assertIn(rule, queue)

    def test_only_merged_preflight_consumers_enable_single_parent(self):
        consumers = 0
        for path in (ROOT / ".github").rglob("*.yml"):
            text = path.read_text(encoding="utf-8")
            for step in text.split("uses: orimovo/scurry@latest")[1:]:
                inputs = step.split("\n      - ")[0]
                self.assertEqual("preflight-single-parent: true" in inputs,
                                 "preflight-merged:" in inputs, path)
                consumers += "preflight-single-parent: true" in inputs
        self.assertGreater(consumers, 0)

    def test_preflight_input_policies_match_the_artifact(self):
        notes = " PROGRESS.md SCRATCHPAD.md SUGGESTIONS.md"
        # A test-only merge can reuse binaries, never stale test executables.
        for path, count, roots in [
            ("actions/ci-profile/action", 1, "progress site tests"),
            ("workflows/prebuild-linux", 2, "progress site tests"),
            ("workflows/ci-benchmarks", 1, "progress site tests"),
            ("workflows/docs-site", 1, "progress site tests"),
            ("workflows/prebuild-archive", 1, "progress site"),
            ("workflows/tests", 3, "progress site"),
        ]:
            lines = (ROOT / ".github" / (path + ".yml")).read_text().splitlines()
            policies = [lines[i + 1].strip() for i, line in enumerate(lines)
                        if line.strip().startswith("preflight-key:")]
            self.assertEqual(policies, ["preflight-noninputs: " + roots + notes] * count, path)

    def test_tracking_notes_are_not_referenced_by_the_build_or_archives(self):
        # Fail if a Rust source, test, build script or Cargo manifest starts
        # consuming one of the files omitted from Preflight.
        for name in ("PROGRESS.md", "SCRATCHPAD.md", "SUGGESTIONS.md"):
            info = subprocess.check_output(["git", "ls-files", "--stage", "--", name], cwd=ROOT, text=True)
            self.assertRegex(info, rf"^100644 [0-9a-f]+ 0\t{re.escape(name)}$")
        scan = subprocess.run(["git", "grep", "-nEi", r"(PROGRESS|SCRATCHPAD|SUGGESTIONS)\.md",
                               "--", "*.rs", "Cargo.toml", "*/Cargo.toml", ".cargo"],
                              cwd=ROOT, capture_output=True, text=True)
        self.assertEqual(scan.returncode, 1, scan.stdout + scan.stderr)

    def test_scurry_follows_latest_in_workflows_and_nested_actions(self):
        seen = False
        for path in (ROOT / ".github").rglob("*.y*ml"):
            lines = path.read_text(encoding="utf-8").splitlines() + [""]
            for number, line in enumerate(lines):
                if "orimovo/scurry" not in line.lower():
                    continue
                self.assertTrue(scurry_latest(line, lines[number + 1]), f"{path}:{number + 1}: {line.strip()}")
                seen = True
        self.assertTrue(seen)

    def test_scurry_rejects_mixed_versions_and_branch_checkouts(self):
        for name in ("orimovo/scurry", "orimovo/scurry/cleanup", "orimovo/scurry/wait-artifacts"):
            self.assertTrue(scurry_latest(f"  - uses: {name}@latest", ""))
            for ref in ("main", "a" * 40, "v0.3.0-beta.16", "latest-other", ""):
                self.assertFalse(scurry_latest(f"uses: {name}@{ref}", ""))
        repo = "repository: orimovo/scurry"
        self.assertTrue(scurry_latest(repo, "ref: refs/tags/latest"))
        for ref in ("ref: refs/heads/latest", "ref: main", "ref: " + "b" * 40, ""):
            self.assertFalse(scurry_latest(repo, ref))

    def test_ci_targets_and_link_settings(self):
        for system, arch in (("Linux", "X64"), ("Windows", "X64"), ("Linux", "ARM64"),
                             ("Windows", "ARM64"), ("macOS", "X64")):
            minimal, flags = profile.recipe("minimal", system, arch)
            self.assertIn("--no-default-features", minimal)
            self.assertEqual(flags, {})
            dev, flags = profile.recipe("dev", system, arch)
            self.assertEqual(dev[-3:], ["--features", "host,mcp,fmt,lsp,debug,ide,fast-build", "--bins"])
            self.assertEqual(dev[:2] == ["bash", "tools/debian12.sh"], system == "Linux")
            if (system, arch) == ("Linux", "X64"):
                self.assertEqual(flags, {"CARGO_PROFILE_RELEASE_LTO": "thin", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "4",
                                         "CARGO_PROFILE_RELEASE_OPT_LEVEL": "z"})
            elif (system, arch) == ("Linux", "ARM64"):
                self.assertEqual(flags, {})
            elif (system, arch) == ("Windows", "X64"):
                self.assertEqual(flags, {"CARGO_PROFILE_RELEASE_LTO": "thin", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16"})
            else:
                self.assertEqual(flags, {"CARGO_PROFILE_RELEASE_LTO": "off", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "64",
                                         "CARGO_PROFILE_RELEASE_OPT_LEVEL": "1"})
        self.assertEqual(profile.recipe("dev", "Linux", "ARM64", native_ci=False), (
            profile.recipe("dev", "Linux", "ARM64")[0], {}))
        self.assertEqual(profile.recipe("static", "Linux", "X64")[0][-2:], ["--target", profile.MUSL])
        with self.assertRaises(ValueError):
            profile.recipe("static", "Linux", "ARM64")

    def test_linux_arm_preflight_and_main_keep_the_same_release_recipe(self):
        with patch.dict(os.environ, {"RUNNER_OS": "Linux", "RUNNER_ARCH": "ARM64"}, clear=True), \
                patch.object(profile.subprocess, "run") as run:
            profile.main("build-full", "dev")
            full = run.call_args
            profile.main("build", "dev")
            self.assertEqual(full.args, run.call_args.args)
            self.assertIn("--release", full.args[0])
            self.assertNotIn("CARGO_PROFILE_RELEASE_OPT_LEVEL", full.kwargs["env"])
            self.assertEqual(full, run.call_args)
        workflow = (ROOT / ".github/workflows/ci-package-arm64.yml").read_text()
        self.assertIn("- id: dev\n        if: inputs.restore\n", workflow)
        self.assertIn("if: steps.dev.outputs.hit != 'true'", workflow)

    def test_arm_profiles_overlap_without_losing_either_installer(self):
        workflows = ROOT / ".github/workflows"
        workflow = (workflows / "ci-package-arm64.yml").read_text()
        production, rest = workflow.split("\n  package-linux-arm64-minimal:\n")[1].split("\n  package-linux-arm64:\n")
        dev, windows = rest.split("\n  package-native:\n")
        self.assertNotIn("needs:", workflow)
        self.assertIn("profile: [minimal, dev]", windows)
        self.assertIn("fail-fast: false", windows)
        self.assertIn("steps: *native-steps", windows)
        self.assertIn("PROFILE: minimal", production)
        self.assertIn("PROFILE: ${{ matrix.profile }}", windows)
        self.assertIn("profile: ${{ env.PROFILE }}", production)
        self.assertIn("env.PROFILE == 'minimal' && '--production' || ''", production)
        self.assertIn("if: runner.os == 'Linux'", production)
        self.assertIn("name: package-linux-arm64-production", production)
        self.assertIn("producers: package-linux-arm64-minimal", dev)
        self.assertIn("name: package-linux-arm64-production", dev)
        self.assertLess(dev.index("tools/dist.py"), dev.index("scurry/wait-artifacts@"))
        self.assertLess(dev.index("actions/download-artifact@"), dev.index("bash tests/installer/debian12.sh dist"))
        self.assertLess(dev.index("bash tests/installer/debian12.sh dist"), dev.index("tools/ci_profile.py seed dev"))
        self.assertIn("ci.yml: package-linux-arm64-production", (workflows / "artifact-cleanup.yml").read_text())
        self.assertEqual(workflow.count("save-if: ${{ github.event_name == 'push' && github.ref == 'refs/heads/main' }}"), 2)

    def test_manual_x64_cache_is_separate_from_pr_and_release_profiles(self):
        ci = (ROOT / ".github/workflows/ci-package-x64.yml").read_text()
        cache = ci.split("      - id: main-key\n")[1].split("      - uses: Swatinem/rust-cache@")[0]
        for rule in ("!inputs.candidate", "!inputs.restore", "github.event_name == 'workflow_dispatch'",
                     "github.ref == 'refs/heads/main'", "runner.environment == 'github-hosted'",
                     "runner.arch == 'X64'", "matrix.profile == 'dev' || matrix.profile == 'minimal'",
                     "steps.main-cache.outputs.cache-hit == 'true'"):
            self.assertIn(rule, cache)
        self.assertNotIn("restore-keys:", cache)
        self.assertEqual(ci.count("steps.main-hit.outputs.hit != 'true'"), 2)
        self.assertIn("steps.local-build.outcome == 'success'", ci)
        self.assertLess(ci.index("Fetch the catalogue"), ci.index("id: local-build"))
        self.assertLess(ci.index("id: local-build"), ci.index("tools/ci_profile.py main-save"))
        self.assertIn("Package production", ci)
        self.assertIn("Package developer tools", ci)

    def test_main_key_includes_head_platform_and_build_settings(self):
        env = {"RUNNER_OS": "Windows", "RUNNER_ARCH": "X64", "ImageVersion": "v1",
               "GITHUB_SHA": "a" * 40, "VCToolsVersion": "tools"}
        def key(**change):
            with patch.dict(os.environ, dict(env, **change), clear=True):
                return profile.main_key("dev", "recipe")
        original = key()
        for field in env:
            self.assertNotEqual(original, key(**{field: "alternate"}))
        with patch.dict(os.environ, env, clear=True):
            self.assertNotEqual(original, profile.main_key("minimal", "recipe"))
            self.assertNotEqual(original, profile.main_key("dev", "other recipe"))
        with self.assertRaises(ValueError):
            key(ImageVersion="")

    def test_main_bundle_rejects_stale_and_corrupt_binaries(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache, local, target = root / "cache", root / "local", root / "installed"
            expected = profile.names("dev", "Windows")
            local.mkdir()
            for name in expected:
                (local / name).write_bytes(name.encode())
            profile.store_main(cache, local, expected, "key")
            with self.assertRaises(ValueError):
                profile.restore_main(cache, target, expected, "different")
            self.assertFalse(target.exists())
            profile.restore_main(cache, target, expected, "key")
            self.assertEqual(sorted(x.name for x in target.iterdir()), sorted(expected))
            (cache / "profile.zip").write_bytes(b"truncated")
            with self.assertRaises(ValueError):
                profile.restore_main(cache, root / "bad", expected, "key")
            self.assertFalse((root / "bad").exists())

    def test_arm_seed_matches_the_build_image_settings_and_git_inputs(self):
        command, flags = profile.recipe("dev", "Linux", "ARM64")
        with patch.dict(os.environ, {"ImageVersion": "1"}), \
                patch.object(profile, "identity", return_value="a") as identity:
            # Exercise the actual git ls-tree invocation, including its supported pathspecs.
            key = profile.arm_name(command, flags)
            self.assertTrue(key.startswith("linux-arm64-dev-"))
            os.environ["ImageVersion"] = "2"
            self.assertNotEqual(key, profile.arm_name(command, flags))
            os.environ["ImageVersion"] = "1"
            identity.return_value = "b"
            self.assertNotEqual(key, profile.arm_name(command, flags))
            with patch.object(profile.subprocess, "check_output") as listing:
                listing.return_value = b"1\tsrc/a.rs\0"
                base = profile.arm_name(command, flags)
                listing.return_value += b"2\tprogress/test.md\0" + b"3\tsite/locales/name\0"
                self.assertEqual(base, profile.arm_name(command, flags))
                for name in (b"PROGRESS.md", b"SCRATCHPAD.md", b"SUGGESTIONS.md"):
                    listing.return_value += b"100644 blob a\t" + name + b"\0"
                self.assertEqual(base, profile.arm_name(command, flags))
                original = listing.return_value
                for path in (b"100644 blob b\tother/PROGRESS.md", b"100644 blob c\tPROGRESS.md.bak",
                             b"120000 blob d\tSUGGESTIONS.md"):
                    listing.return_value = original + path + b"\0"
                    self.assertNotEqual(base, profile.arm_name(command, flags))
                listing.return_value = original + b"4\tdocs/guide.md\0"
                self.assertNotEqual(base, profile.arm_name(command, flags))

    def test_arm_seed_requires_the_successful_main_attempt_and_hosted_upload(self):
        revision = "a" * 40
        source = dict(id=1, head_branch="main", head_sha=revision, repository_id=7, head_repository_id=7)
        item = dict(workflow_run=source, name="build", expired=False, id=123, size_in_bytes=100)
        run = dict(id=1, head_sha=revision, run_attempt=2, path=".github/workflows/ci.yml", event="push",
                   head_branch="main", status="completed", conclusion="success", repository=dict(id=7),
                   head_repository=dict(id=7))
        job = dict(id=9, run_id=1, run_attempt=2, head_sha=revision, name="package-arm64 / package-linux-arm64",
                   runner_group_id=0, runner_group_name="GitHub Actions", conclusion="success")
        base = {"sha": revision}
        pages = {f"compare/{revision}...refs%2Fheads%2Fmain?per_page=1": {"merge_base_commit": base},
                 "actions/artifacts?name=build&per_page=10": {"artifacts": [item]}, "actions/runs/1": run,
                 "actions/runs/1/attempts/2/jobs?per_page=100": {"jobs": [job]}}
        receipt = b"2026-12-28T12:34:56.789Z Uploaded build artifact 123\n"

        def get(path):
            return receipt if path == "actions/jobs/9/logs" else json.dumps(pages[path])

        self.assertEqual(profile.arm_artifact("build", 7, get), item)
        for entry, field, value in ((base, "sha", "other"), (item, "expired", True), (source, "head_repository_id", 8),
                                    (run, "head_sha", "other"), (run, "event", "pull_request"),
                                    (run, "conclusion", "failure"), (run, "path", "other.yml"),
                                    (job, "runner_group_id", 1), (job, "run_attempt", 1),
                                    (job, "conclusion", "failure"), (item, "id", 12)):
            with self.subTest(field=field), patch.dict(entry, {field: value}), \
                    self.assertRaises((StopIteration, ValueError)):
                profile.arm_artifact("build", 7, get)

    def test_arm_seed_validates_digest_before_installation(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            binaries = profile.names("dev", "Linux")
            for name in binaries:
                (root / name).write_bytes(b"binary")
            profile.pack(root / "bundle", root, binaries)
            outer = root / "artifact.zip"
            with zipfile.ZipFile(outer, "w") as archive:
                archive.write(root / "bundle", "preflight-dev.zip")
            item = dict(size_in_bytes=outer.stat().st_size, digest="bad")
            with self.assertRaises(ValueError):
                profile.unpack_arm(outer, item, root / "installed")
            self.assertFalse((root / "installed").exists())
            item["digest"] = "sha256:" + hashlib.sha256(outer.read_bytes()).hexdigest()
            profile.unpack_arm(outer, item, root / "installed")
            self.assertEqual(sorted(p.name for p in (root / "installed").iterdir()), sorted(binaries))

    def test_apple_silicon_profiles_match_the_pinned_cross_build(self):
        target = ["--target", "aarch64-apple-darwin"]
        for name, source in (("macos-prod", "minimal"), ("macos-dev", "dev")):
            cmd, flags = profile.recipe(name, "Linux", "X64")
            native, settings = profile.recipe(source, "macOS", "X64", native_ci=False)
            self.assertEqual(cmd, native + target)
            self.assertEqual(flags, settings)
            self.assertEqual(profile.names(name, "Linux"), profile.names(source, "macOS"))
            with self.assertRaises(ValueError):
                profile.recipe(name, "Linux", "ARM64")
            with patch.object(profile.subprocess, "check_output", return_value="compiler"), patch.dict(os.environ, clear=True):
                key = profile.identity(cmd, flags)
                sdk = Path("target/macos-cross").resolve()
                os.environ.update(SDKROOT=str(sdk), CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=str(sdk / "macos-clang"))
                self.assertEqual(key, profile.identity(cmd, flags))
                os.environ["SDKROOT"] = "other"
                self.assertNotEqual(key, profile.identity(cmd, flags))

    def test_intel_profiles_use_the_native_recipe_and_bind_the_sdk(self):
        for name in ("minimal", "dev"):
            cmd, flags = profile.recipe("intel-" + name, "macOS", "ARM64")
            native, settings = profile.recipe(name, "macOS", "X64")
            self.assertEqual((cmd, flags), (native + ["--target", "x86_64-apple-darwin"], settings))
            self.assertEqual(profile.names("intel-" + name, "macOS"), profile.names(name, "macOS"))
            with patch.object(profile.subprocess, "check_output", return_value="compiler") as read:
                key = profile.identity(cmd, flags)
                read.side_effect = lambda argv, **kw: "new SDK" if argv[0] == "xcrun" else "compiler"
                self.assertNotEqual(profile.identity(cmd, flags), key)
            with patch.dict(os.environ, RUNNER_OS="macOS", RUNNER_ARCH="X64"), patch.object(profile, "install") as stage:
                profile.main("install", "intel-" + name)
                stage.assert_called_once_with(Path(f"target/preflight-intel-{name}.zip"), Path("target/release"),
                                              profile.names(name, "macOS"))

    def test_key_includes_profile_and_environment(self):
        with patch.object(profile.subprocess, "check_output", return_value="compiler"):
            command, flags = profile.recipe("dev", "Linux", "X64")
            original = profile.identity(command, flags)
            self.assertNotEqual(original, profile.identity(command, {}))
            self.assertNotEqual(original, profile.identity(*profile.recipe("minimal", "Linux", "X64")))
            for key in ("KSCRIPT_FAST_TARGET", "KSCRIPT_CATALOGUE_PUBLIC_KEY", "RUSTFLAGS"):
                with patch.dict(os.environ, {key: "different"}):
                    self.assertNotEqual(original, profile.identity(command, flags))

    def test_profile_round_trip_and_unexpected_members(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            expected = profile.names("dev", "Windows")
            self.assertEqual(expected, ["kscript.exe", "kscript-fmt.exe", "kscript-css.exe"])
            path = root / "profile.zip"
            for name in expected:
                (root / name).write_bytes(name.encode())
            profile.pack(path, root, expected)
            profile.install(path, root / "release", expected)
            for name in expected:
                self.assertEqual((root / "release" / name).read_bytes(), name.encode())
            with self.assertRaises(ValueError):
                profile.install(path, root / "wrong", profile.names("minimal", "Windows"))
            with zipfile.ZipFile(path, "a") as archive:
                archive.writestr("../extra", b"wrong")
            with self.assertRaises(ValueError):
                profile.install(path, root / "wrong", expected)
            self.assertFalse((root / "wrong").exists())

    def test_invalid_final_file_leaves_previous_cli_intact(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "kscript").write_bytes(b"previous")
            path = root / "profile.zip"
            with zipfile.ZipFile(path, "w") as archive:
                archive.writestr("kscript", b"new")
                archive.writestr("kscript-fmt", b"new")
                link = zipfile.ZipInfo("kscript-css")
                link.external_attr = (stat.S_IFLNK | 0o755) << 16
                archive.writestr(link, b"kscript")
            with self.assertRaises(ValueError):
                profile.install(path, root, profile.names("dev", "Linux"))
            self.assertEqual((root / "kscript").read_bytes(), b"previous")

    def test_pr_dependencies_use_the_main_producers_job_names(self):
        workflows = ROOT / ".github/workflows"
        prebuild = (workflows / "prebuild-linux.yml").read_text()
        ci = (workflows / "ci-package-x64.yml").read_text() + (workflows / "ci-package-arm64.yml").read_text()
        package = (workflows / "prebuild-package.yml").read_text()
        # The pinned rust-cache action appends GITHUB_JOB to key. shared-key
        # instead takes the complete prefix, including the original job name.
        for suffix, job in (("", "package"), ("-minimal", "package"), ("-static", "package"),
                            ("", "package-linux-dev"), ("-minimal", "package-linux-minimal"),
                            ("", "package-linux-arm64"), ("", "package-linux-arm64-minimal"),
                            ("-minimal", "package-native"), ("", "package-native")):
            self.assertIn(f"\n  {job}:\n", ci)
            self.assertIn(f"'package-debian-12{suffix}-{job}'", package)
        self.assertIn("shared-key: soak-soak-build", prebuild)
        self.assertIn("shared-key: docs-build", prebuild)
        for workflow in (package, prebuild):
            self.assertEqual(workflow.count("Swatinem/rust-cache@"), workflow.count("save-if: false"))
        self.assertIn("shared-key: intel-${{ matrix.profile }}-cross", (workflows / "intel.yml").read_text())

    def test_native_preflight_runs_the_same_nine_jobs_in_four_groups(self):
        workflows = ROOT / ".github/workflows"
        prebuild = (workflows / "prebuild.yml").read_text()
        package = (workflows / "prebuild-package.yml").read_text()
        call = "uses: ./.github/workflows/prebuild-package.yml"
        self.assertEqual(prebuild.count(call), 2)
        for group, runner in (("linux-x64", "ubuntu-24.04"), ("linux-arm64", "ubuntu-24.04-arm"),
                              ("windows-x64", "windows-2022"), ("windows-arm64", "windows-11-arm")):
            job = prebuild.split(f"\n  package-{group}:\n")[1].split("\n\n")[0]
            self.assertEqual("actions: read" in job, group == "linux-arm64")
            if group.endswith("-x64"):
                file = f"prebuild-{group.split('-')[0]}.yml"
                self.assertIn(f"uses: ./.github/workflows/{file}", job)
                job = (workflows / file).read_text().split("  package:")[1].split("\n\n")[0]
            self.assertIn(call, job)
            self.assertIn(f"os: {runner}", job)
            self.assertNotIn("needs:", job)
        self.assertNotIn("permissions:", package)
        self.assertIn("if: inputs.os == 'ubuntu-24.04-arm' && matrix.profile == 'dev'", package)
        self.assertIn("if: steps.warm.outputs.hit != 'true'", package)
        self.assertIn("runs-on: ${{ inputs.os }}", package)
        self.assertIn("fail-fast: false", package)
        self.assertIn("""inputs.os == 'ubuntu-24.04' && '["minimal","dev","static"]' || '["minimal","dev"]'""", package)
        self.assertIn("ref: ${{ github.event.pull_request.head.sha }}", package)
        self.assertIn("RUSTFLAGS: -D warnings", package)
        self.assertIn("KSCRIPT_TEST_DENY_WARNINGS: '1'", package)
        self.assertIn("if: inputs.os == 'windows-11-arm'", package)
        self.assertLess(package.index("tools/dist.py"), package.index("mode: save"))
        self.assertIn("profile: ${{ matrix.profile }}", package)

    def test_ci_fallback_and_release_isolation(self):
        ci = "".join((ROOT / ".github/workflows" / file).read_text()
                     for file in ("ci-package-x64.yml", "ci-package-arm64.yml", "ci.yml"))
        prebuild = (ROOT / ".github/workflows/prebuild.yml").read_text()
        self.assertIn("restore: &profile-event ${{ !inputs.candidate", ci)
        self.assertIn("github.ref_type == 'branch' && github.ref != 'refs/heads/main'", ci)
        for step in ("dev", "profile"):
            block = ci.split("      - id: " + step + "\n")[1]
            self.assertIn("continue-on-error: true", block.split("uses: ./.github/actions/ci-profile")[0])
            self.assertIn(f"if: steps.{step}.outputs.hit != 'true'", block)
        self.assertIn("CARGO_PROFILE_RELEASE_LTO: 'fat'", ci)
        self.assertIn("bash tests/installer/debian12.sh dist", ci)
        self.assertIn("package-native", ci.split("  ci-ok:\n")[1])
        self.assertIn("env.NATIVE", ci)
        self.assertIn("steps.dev.outcome == 'skipped' && 'build-full' || 'build'", ci)
        intel = (ROOT / ".github/workflows/intel.yml").read_text()
        for caller in (ci, prebuild):
            self.assertIn("uses: ./.github/workflows/intel.yml", caller)
        self.assertIn("package-intel", ci.split("  ci-ok:\n")[1].split("permissions:")[0])
        cross, verify = intel.split("\n  verify:\n")
        self.assertIn("runs-on: macos-15\n", cross)
        self.assertIn("rustup target add x86_64-apple-darwin", cross)
        self.assertIn("runs-on: macos-15-intel", verify)
        self.assertIn("needs: production", verify)
        self.assertIn("profile: [minimal]", cross.split("  production:")[1])
        self.assertIn("profile: [dev]", cross.split("  production:")[0])
        self.assertIn("steps: *cross-steps", cross)
        self.assertLess(verify.index("--output dist --production"), verify.index("scurry/wait-artifacts@"))
        self.assertLess(verify.index("scurry/wait-artifacts@"), verify.index("name: intel-dev-"))
        self.assertIn("if: github.run_attempt == '1'", verify)
        for name in ("minimal", "dev"):
            self.assertIn("name: intel-" + name + "-${{ github.run_attempt }}", verify)
            self.assertIn("if ! python3 -I tools/ci_profile.py install intel-" + name, verify)
            self.assertIn("python3 -I tools/ci_profile.py build " + name, verify)
        self.assertEqual(verify.count("tools/dist.py"), 2)
        for os_name in ("windows-11-arm", "ubuntu-24.04-arm"):
            self.assertIn(os_name, ci)
            self.assertIn(os_name, prebuild)
        self.assertNotIn("preflight", (ROOT / ".github/workflows/release.yml").read_text())
