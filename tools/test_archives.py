"""The shared nextest build must cover the same targets as a local build."""

import json
import os
import re
import shlex
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parent))
import archive_key  # noqa: E402

WORKFLOW = (Path(__file__).resolve().parents[1] / ".github/workflows/tests.yml").read_text(encoding="utf-8")


class TestArchives(unittest.TestCase):
    def test_only_one_hosted_mac_saves_fresh_verified_downloads(self):
        restore = WORKFLOW.split("      - &mac-downloads", 1)[1].split("      - &install-nextest", 1)[0]
        self.assertIn("runner.os == 'macOS' && runner.environment == 'github-hosted' && !inputs.candidate", restore)
        self.assertIn("hashFiles('catalogue.json', 'tools/nextest.py', 'tools/catalogue.py', 'tools/ci_downloads.py')", restore)
        self.assertNotIn("restore-keys", restore)
        self.assertIn("steps.downloads.outputs.cache-hit == 'true' && 'read'", WORKFLOW)
        self.assertEqual(WORKFLOW.count("key: *download-key"), 1)
        writer = WORKFLOW.split("        id: writer\n", 1)[1].split("      # The other crates", 1)[0]
        for condition in ("github.event_name == 'push' && github.ref == 'refs/heads/main' && !inputs.candidate",
                          "runner.os == 'macOS' && runner.environment == 'github-hosted'",
                          "matrix.suite == 'default' && matrix.shard == 1",
                          "steps.downloads.outcome == 'success' && !steps.downloads.outputs.cache-matched-key",
                          "steps.writer.outcome == 'success' && env.STAGE_TEST_DOWNLOADS == 'write'"):
            self.assertIn(condition, writer)
        for check in ("tools/catalogue.py fetch", "*install-nextest"):
            self.assertLess(writer.index(check), writer.index("actions/cache/save@"))
        script = textwrap.dedent(writer.split("        run: |\n", 1)[1].split("      # After rust-cache", 1)[0])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "env"
            env = dict(os.environ, RUNNER_TEMP=tmp, GITHUB_ENV=str(out))
            subprocess.run(["bash", "-c", script], env=env, check=True)
            self.assertEqual(out.read_text().strip(), "STAGE_TEST_DOWNLOADS=write")
            out.unlink()
            (Path(tmp) / "kscript-test-downloads").mkdir()
            subprocess.run(["bash", "-c", script], env=env, check=True)
            self.assertFalse(out.exists())

    def test_archive_has_the_same_targets_and_unfiltered_partitions(self):
        producer, tests = WORKFLOW.split("\n  archives:\n")[1].split("\n  frontend:\n")
        partition = "--no-fail-fast --partition count:${{ matrix.shard }}/${{ env.PARTITIONS }}"
        local = "run: cargo nextest run --locked " + partition
        shared = "run: cargo nextest archive --locked --archive-file target/tests.tar.zst"
        targets = [line.strip()[len(local):] for line in tests.splitlines() if line.strip().startswith(local)]
        archive = [line.strip()[len(shared):] for line in producer.splitlines() if line.strip().startswith(shared)]
        default = "tools/host_shards.py --default ${{ matrix.shard }} ${{ env.PARTITIONS }}"
        self.assertIn(default + " --locked\n", tests)
        self.assertIn(default + "\n          --archive-file target/archive/tests.tar.zst "
                      "--extract-to . --extract-overwrite\n", tests)
        self.assertEqual(len(targets), 1)
        targets.insert(0, "")  # default fallback uses --locked with no additional targets
        self.assertEqual(targets, archive)
        self.assertIn("run: cargo nextest run --archive-file target/archive/tests.tar.zst "
                      "--extract-to . --extract-overwrite " + partition + "\n", tests)

    def test_only_host_archives_use_the_optimised_cli_and_shared_site(self):
        producer, tests = WORKFLOW.split("\n  archives:\n")[1].split("\n  frontend:\n")
        self.assertEqual(WORKFLOW.count("RUSTC_WORKSPACE_WRAPPER:"), 1)
        compile_cli = producer.split("RUSTC_WORKSPACE_WRAPPER:")[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'host'", compile_cli)
        self.assertEqual(WORKFLOW.count("KSCRIPT_TEST_DOCS_DIR:"), 3)
        share = tests.split("KSCRIPT_TEST_DOCS_DIR:")[1].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'host'", share)
        self.assertIn("steps.archive.outputs.ready == 'true'", share)
        self.assertIn("KSCRIPT_REQUIRE_RELEASED_CATALOGUE", share)

    def test_warm_workers_check_early_and_keep_their_cold_interval(self):
        for name in ("tests", "ci-package-x64", "ci-package-macos", "intel"):
            path = Path(__file__).resolve().parents[1] / ".github/workflows" / (name + ".yml")
            workflow = path.read_text(encoding="utf-8")
            waits = workflow.count("uses: orimovo/scurry/wait-artifacts@")
            self.assertGreater(waits, 0)
            self.assertEqual(workflow.count("interval: '30'\n          fast-start: 'true'"), waits)
        workers = WORKFLOW.split("steps: &scurry-steps")[1].split("  scurry-coverage:")[0]
        self.assertIn("interval: ${{ runner.os == 'macOS' && '30' || '45' }}\n          fast-start: 'true'", workers)

    def test_frontend_workers_match_their_archive_and_reserve_the_default_mac_producer(self):
        for suffix, system in (("", "ubuntu-24.04"), ("-macos", "macos-15"),
                               ("-windows", "windows-2022"), ("-default", "ubuntu-24.04"),
                               ("-default-macos", "macos-15"), ("-default-windows", "windows-2022")):
            producer = WORKFLOW.split(f"\n  archives{suffix}:\n")[1].split("\n\n")[0]
            consumer = WORKFLOW.split(f"\n  frontend{suffix}:\n")[1].split("\n\n")[0]
            for job in (producer, consumer):
                self.assertIn(f"contains(fromJSON(inputs.os), '{system}')", job)
                self.assertIn(f"os: [{system}]", job)
                self.assertIn("suite: [default]" if suffix.startswith("-default") else "suite: [host]", job)
                self.assertIn("fail-fast: false", job)
            if suffix == "-default-macos":
                self.assertIn("needs: archives-default-macos", consumer)
            else:
                self.assertNotIn("needs:", consumer)
            self.assertIn("if: inputs.archives && !inputs.docs && inputs.only == ''", producer)
            self.assertIn("!cancelled() && !inputs.docs", consumer)
            if suffix:
                self.assertIn("steps: *archive-steps", producer)
                self.assertIn("steps: *frontend-steps", consumer)
            if suffix.startswith("-default"):
                self.assertIn("!cancelled() && !inputs.docs && inputs.only == ''", consumer)
            elif suffix == "-macos":
                self.assertIn("shard: ${{ fromJSON(inputs.of == 4 && (inputs.archives && inputs.only == '' && '[1]' || '[1, 2, 3]') || inputs.shards) }}", consumer)
                self.assertIn("inputs.of == 4 && matrix.os == 'macos-15' && matrix.suite == 'host' && (inputs.archives && inputs.only == '' && 1 || 3) ||", WORKFLOW)
            elif suffix == "-windows":
                self.assertIn("shard: ${{ fromJSON(inputs.of == 4 && '[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]' || inputs.shards) }}", consumer)
                self.assertIn("inputs.of == 4 && matrix.os == 'windows-2022' && matrix.suite == 'host' && 10 ||", WORKFLOW)
            else:
                self.assertIn("inputs.of == 4 && matrix.os == 'ubuntu-24.04' && matrix.suite == 'host' && 2 ||", WORKFLOW)
                self.assertIn("shard: ${{ fromJSON(inputs.of == 4 && '[1, 2]' || inputs.shards) }}", consumer)
        self.assertNotIn("needs.*.result", WORKFLOW)
        self.assertIn("shared-key: frontend-frontend", WORKFLOW.split("\n  frontend:\n")[1].split("\n\n")[0])

    def test_workers_install_the_pinned_compiler_and_linux_musl_before_handoff(self):
        install = WORKFLOW.split("      - &test-toolchain\n", 1)[1].split("      - &install-nextest", 1)[0]
        root = Path(__file__).resolve().parents[1]
        prebuild = (root / ".github/workflows/prebuild-archive.yml").read_text(encoding="utf-8")
        for preparation in (install, prebuild.split("      - id: identity", 1)[0]):
            self.assertIn("WORKER: ${{ runner.environment }}", preparation)
            self.assertIn("run: bash tools/archive_toolchain.sh", preparation)
        self.assertLess(prebuild.index("tools/archive_toolchain.sh"), prebuild.index("Swatinem/rust-cache@"))
        shell = (root / "tools/archive_toolchain.sh").read_text(encoding="utf-8")
        script = 'rustup() { echo "$*"; }\n' + shell
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "rust-toolchain.toml").write_bytes(b'[toolchain]\r\nchannel = "1.95.0"\r\n')
            for platform in ("Linux", "Windows", "macOS"):
                out = root / platform
                env = dict(os.environ, RUNNER_OS=platform, WORKER="github-hosted", GITHUB_ENV=str(out))
                command = subprocess.check_output(["bash", "-eo", "pipefail", "-c", script],
                                                  cwd=root, env=env, text=True)
                target = " --target x86_64-unknown-linux-musl" if platform == "Linux" else ""
                self.assertEqual(command.strip(), "toolchain install 1.95.0 --profile minimal --no-self-update" + target)
                self.assertEqual(out.read_text().strip(), "RUSTUP_TOOLCHAIN=1.95.0")
        for pool in ("frontend", "scurry"):
            worker = WORKFLOW.split(f"steps: &{pool}-steps")[1].split("uses: orimovo/scurry")[0]
            self.assertIn("- *test-checkout\n      - *test-toolchain", worker)
        self.assertNotIn("*test-toolchain", WORKFLOW.split("\n  parallel:\n")[1].split("\n  scurry-host:")[0])

    def test_windows_lint_uses_the_archive_cache_toolchain_and_both_components(self):
        parallel = WORKFLOW.split("\n  parallel:\n")[1].split("\n  scurry-host:")[0]
        setup = parallel.split("Swatinem/rust-cache@")[0]
        self.assertIn("if: runner.os == 'Windows' && matrix.check == 'lint'", setup)
        self.assertIn("WORKER: ${{ runner.environment }}", setup)
        self.assertIn("run: bash tools/archive_toolchain.sh --lint", setup)
        shell = Path(__file__).with_name("archive_toolchain.sh").read_text(encoding="utf-8")
        script = 'rustup() { echo "$*"; }\n' + shell
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "rust-toolchain.toml").write_bytes(b'[toolchain]\r\nchannel = "1.95.0"\r\n')
            out = root / "worker"
            env = dict(os.environ, RUNNER_OS="Windows", WORKER="github-hosted", GITHUB_ENV=str(out))
            command = subprocess.check_output(["bash", "-eo", "pipefail", "-c", script, "bash", "--lint"],
                                              cwd=root, env=env, text=True)
            self.assertEqual(command.strip(), "toolchain install 1.95.0 --profile minimal --no-self-update "
                             "--component rustfmt --component clippy")
            self.assertEqual(out.read_text().strip(), "RUSTUP_TOOLCHAIN=1.95.0")

    def test_mac_workers_use_one_matrix_per_archive_and_verify_the_selected_host_pool(self):
        main = "inputs.early_macos"
        caller = (Path(__file__).parents[1] / ".github/workflows/ci.yml").read_text()
        self.assertIn("early_macos: ${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && "
                      "!inputs.candidate && needs.platforms.outputs.archive_match == 'true' }}", caller)
        self.assertIn("tools/ci_platforms.py --archive-match --head HEAD --branch HEAD^2", caller)
        default = WORKFLOW.split("\n  frontend-default-macos:\n")[1].split("\n\n")[0]
        self.assertIn("needs: archives-default-macos", default)
        self.assertNotIn("early_macos", default)
        # A skipped producer must still allow archive-free test runs.
        self.assertIn("!cancelled() && !inputs.docs && inputs.only == '' && "
                      "contains(fromJSON(inputs.os), 'macos-15') }}", default)
        self.assertIn("steps: *frontend-steps", default)
        self.assertNotIn("frontend-default-macos-ordered:", WORKFLOW)
        early = WORKFLOW.split("\n  scurry-macos:\n")[1].split("\n\n")[0]
        ordered = WORKFLOW.split("\n  scurry-macos-ordered:\n")[1].split("\n\n")[0]
        self.assertNotIn("needs:", early)
        self.assertIn("needs: archives-macos", ordered)
        condition = re.search(r"^    if: (.+)$", early, re.M)[1]
        self.assertIn(" && " + main, condition)
        self.assertIn("if: " + condition.replace(main, "!" + main), ordered)
        for key in ("strategy", "env", "runs-on", "steps"):
            value = re.search(f"^    {key}: (.+)$", early, re.M)[1]
            self.assertIn(key + ": " + value.replace("&", "*"), ordered)
        self.assertIn("steps: *scurry-steps", ordered)
        gate = WORKFLOW.split("\n  scurry-macos-coverage:\n")[1].split("\n\n")[0]
        self.assertIn("needs: [archives-macos, scurry-macos, scurry-macos-ordered]", gate)
        self.assertIn("if: ${{ !cancelled() && needs.archives-macos.result == 'success' }}", gate)
        self.assertIn("role: verify", gate)
        self.assertIn("group: macos-host", gate)
        self.assertIn("runs-on: ubuntu-24.04", gate)
        self.assertIn("workers: 10", gate)
        self.assertIn("history-platform: macOS-ARM64", gate)
        self.assertIn("history-platform: ${{ runner.os == 'macOS' && 'macOS-ARM64' || '' }}", WORKFLOW)
        producer = re.search(r"history-key: &host-history (.+)", WORKFLOW)[1]
        self.assertIn("history-key: " + producer.replace("runner.os == 'macOS' && ", ""), gate)

    def test_windows_host_starts_once_and_keeps_cold_builds_ordered(self):
        early = WORKFLOW.split("\n  frontend-windows:\n")[1].split("\n\n")[0]
        ordered = WORKFLOW.split("\n  frontend-windows-ordered:\n")[1].split("\n\n")[0]
        enabled = "!cancelled() && !inputs.docs && contains(fromJSON(inputs.os), 'windows-2022')"
        push = "github.event_name == 'push' && github.ref == 'refs/heads/main' && !inputs.candidate"
        self.assertIn("if: ${{ " + enabled + " && (" + push + ") }}", early)
        self.assertIn("if: ${{ " + enabled + " && !(" + push + ") }}", ordered)
        self.assertIn("strategy: &windows-host-strategy", early)
        self.assertIn("strategy: *windows-host-strategy", ordered)
        self.assertIn("needs: archives-windows", ordered)
        for job in (early, ordered):
            for item in ("env: *test-environment", "runs-on: *test-runner", "steps: *frontend-steps"):
                self.assertIn(item, job)

    def test_worker_prepares_before_attempt_scoped_handoff(self):
        worker = WORKFLOW.split("steps: &frontend-steps")[1].split("\n  frontend-macos:")[0]
        before, after = worker.split("uses: orimovo/scurry/wait-artifacts@")
        for preparation in ("*test-checkout", "rust-cache@", "tools/catalogue.py", "*install-nextest",
                            "run: *test-layout", "cargo nextest run --locked --no-fail-fast -p kscript-meter"):
            self.assertIn(preparation, before)
        self.assertIn("if: inputs.archives && inputs.only == '' && github.run_attempt == 1 && "
                      "(matrix.os != 'windows-2022' || matrix.suite != 'host' || (github.event_name == 'push' && github.ref == 'refs/heads/main' && !inputs.candidate))", before)
        self.assertIn("continue-on-error: true", before)
        transfer = after.split("- id: archive")[0]
        self.assertIn("names: &archive-name", transfer)
        self.assertIn("format('scurry-{0}-host-{1}', runner.os == 'macOS' && 'macos' || 'linux', github.run_attempt)", transfer)
        self.assertIn("format('nextest-{0}-{1}-{2}', matrix.os, matrix.suite, github.run_attempt)", transfer)
        self.assertIn("if: inputs.archives && inputs.only == ''", transfer)
        self.assertIn("continue-on-error: true", transfer)
        self.assertIn("name: *archive-name", transfer)
        self.assertIn("if: steps.download.outcome == 'success'", after)
        self.assertIn("name: nextest-${{ matrix.os }}-${{ matrix.suite }}-${{ github.run_attempt }}", WORKFLOW)
        cleanup = (Path(__file__).parents[1] / ".github/workflows/artifact-cleanup.yml").read_text()
        for os_name in ("ubuntu-24.04", "macos-15", "windows-2022"):
            self.assertIn(f"nextest-{os_name}-default-{{n}}", cleanup)
        self.assertIn("nextest-windows-2022-host-{n}", cleanup)

    def test_weighted_host_workers_use_the_same_planner_on_fallback(self):
        self.assertIn("inputs.of == 4 && matrix.os == 'windows-2022' && matrix.suite == 'host' && 10", WORKFLOW)
        planner = WORKFLOW.split(" -B tools/host_shards.py ${{")[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'host' && runner.os == 'Windows' && inputs.only == '' && (env.PARTITIONS == 8 || env.PARTITIONS == 10)", planner)
        self.assertIn("KSCRIPT_REQUIRE_RELEASED_CATALOGUE", planner)
        self.assertIn("KSCRIPT_TEST_BATCH_NATIVE", planner)
        self.assertIn("KSCRIPT_TEST_DOCS_DIR", planner)
        self.assertNotIn("shell: bash", planner)
        command = WORKFLOW.split(" -B tools/host_shards.py ${{")[1].split("      # Every target")[0]
        self.assertIn("--archive-file target/archive/tests.tar.zst", command)
        self.assertIn('--locked --features "host,lsp,mcp,fmt,debug,ide,fast-build" --bins --tests', command)
        self.assertIn("runner.os == 'Windows' && env.PARTITIONS != 8 && env.PARTITIONS != 10 "
                      "&& inputs.only == '' && steps.archive.outputs.ready == 'true'", WORKFLOW)
        # Eight and ten are special only for the Windows weighted planner.
        self.assertIn("(runner.os != 'Windows' && !inputs.archives || "
                      "runner.os == 'Windows' && env.PARTITIONS != 8 && env.PARTITIONS != 10) "
                      "&& inputs.only == '' && steps.archive.outputs.ready != 'true'", WORKFLOW)

    def test_extra_partitions_cover_each_default_suite_once(self):
        for suffix, os_name, count in (("", "ubuntu-24.04", 11), ("-macos", "macos-15", 16),
                                       ("-windows", "windows-2022", 16)):
            self.assertIn(f"inputs.of == 4 && matrix.os == '{os_name}' && matrix.suite == 'default' && {count} ||",
                          WORKFLOW)
            default = WORKFLOW.split(f"\n  frontend-default{suffix}:\n")[1].split("\n\n")[0]
            full = re.search(r"shard: .*fromJSON\(inputs.of == 4 && '(.+)' \|\| inputs.shards\)", default)
            self.assertEqual(json.loads(full[1]), list(range(1, count + 1)))
        self.assertEqual(WORKFLOW.count("matrix.suite == 'default' && matrix.shard == env.PARTITIONS"), 2)
        self.assertIn("matrix.suite == 'default' && matrix.shard == 2", WORKFLOW)

    def test_parallel_workers_cover_the_same_filters_and_lint_once_per_platform(self):
        frontend, parallel = WORKFLOW.split("\n  frontend:\n")[1].split("\n  parallel:\n")
        parallel = parallel.split("\n  scurry-host:\n")[0]
        self.assertNotIn("needs:", parallel)
        self.assertIn("!inputs.docs && inputs.only == ''", parallel)
        self.assertIn("os: ${{ fromJSON(inputs.os) }}", parallel)
        self.assertIn("check: [tests, tests2, lint]", parallel)
        self.assertIn("exclude:\n          - {os: ubuntu-24.04, check: tests2}", parallel)
        self.assertIn("runner.os == 'Linux' && '1/1' || matrix.check == 'tests' && '1/2' || '2/2'", parallel)
        self.assertIn("if: steps.preflight.outputs.preflight-hit != 'true'", parallel)
        self.assertIn("--locked --features parallel-exec,host --bin kscript --test it", parallel)
        self.assertIn("--archive-file target/tests.tar.zst --extract-to . --extract-overwrite", parallel)
        self.assertIn("if: startsWith(matrix.check, 'tests')\n        run: >-\n          cargo nextest run", parallel)
        self.assertIn("--partition count:", parallel)
        self.assertIn("-E 'kind(bin) | test(/^(parallel|parallel_reads)::/)'", parallel)
        self.assertIn("check: signed", parallel)
        for check, command in (("lint", "cargo clippy --locked --workspace --all-targets --all-features"),
                               ("lint", "cargo fmt --all --check"),
                               ("signed", "python3 -B tests/signed_catalogue.py")):
            self.assertIn(f"if: matrix.check == '{check}'\n        run: {command}", parallel)
            self.assertEqual(WORKFLOW.count(command), 1)
        # A warning of a partial build shows on no other command. One system is enough.
        self.assertEqual(WORKFLOW.count("cargo clippy"), 2)
        partial = parallel.split("name: Clippy without all features")[1]
        self.assertIn('--features "$features" -- -D warnings', partial)
        # The catalogue has its own mandatory check. Its failure must not
        # silently suppress the empty-feature lint on the same runner.
        self.assertLess(parallel.index("python3 -B tests/signed_catalogue.py"),
                        parallel.index("name: Clippy without all features"))
        self.assertIn("startsWith(matrix.check, 'lint-') || matrix.check == 'signed'", parallel)
        self.assertIn("!cancelled() && steps.signed.outcome == 'failure'", parallel)
        self.assertIn('for features in "${sets[@]}"', partial)
        groups = re.findall(r"(lint-\w+|signed)\) sets=\((.*?)\)", partial)
        self.assertCountEqual([key for key, _ in groups],
                              ["signed", *re.findall(r"os: ubuntu-24.04, suite: parallel, check: (lint-\w+)", parallel)])
        self.assertEqual(shlex.split(dict(groups)["signed"]), [""])
        self.assertEqual(shlex.split(dict(groups)["lint-fast"]), ["fast-build", "host,fast-build"])
        self.assertIn("fmt", shlex.split(dict(groups)["lint-tools"]))
        self.assertCountEqual([feature for _, names in groups for feature in shlex.split(names)],
                              ["", "fast-build", "fmt", "parallel-exec,host", "host,fast-build",
                               "stats_alloc", "ide", "host,mcp,lsp,debug"])
        self.assertIn("fail-fast: false", parallel)

    def test_scurry_covers_all_host_targets_and_keeps_the_offline_leg(self):
        config = (Path(__file__).parents[1] / ".config/scurry.yml").read_text()
        self.assertIn('archive --locked --archive-file "$SCURRY_ARCHIVE" --features '
                      'host,lsp,mcp,fmt,debug,ide,fast-build --bins --tests', config)
        self.assertIn("workers: 10", config)
        workers = WORKFLOW.split("\n  scurry-host:\n")[1].split("\n  scurry-coverage:")[0]
        self.assertNotIn("needs:", workers)
        self.assertIn("worker: [0, 1, 2, 3, 4, 5, 6, 7]", workers)
        self.assertIn("KSCRIPT_REQUIRE_RELEASED_CATALOGUE: '1'", workers)
        self.assertIn("KSCRIPT_TEST_BATCH_NATIVE: '0'", workers)
        self.assertIn("needs: [archives, scurry-host]", WORKFLOW)
        mac = WORKFLOW.split("\n  scurry-macos:\n")[1].split("\n  scurry-macos-coverage:")[0]
        self.assertIn("worker: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]", mac)
        self.assertIn("workers: &host-count ${{ runner.os == 'Linux' && '8' || '10' }}", WORKFLOW)
        self.assertEqual(WORKFLOW.count("workers: *host-count"), 2)
        mode = "(github.event_name != 'push' || startsWith(github.ref, 'refs/heads/mergify/merge-queue/'))"
        self.assertIn(mode, mac)
        self.assertIn("runner.os == 'macOS' && " + mode + " && 'kscript-host-195-batched' || ''", WORKFLOW)
        self.assertEqual(WORKFLOW.count("history-key: *host-history"), 1)
        self.assertIn("steps: *scurry-steps", mac)
        self.assertIn("KSCRIPT_REQUIRE_RELEASED_CATALOGUE: '1'", mac)
        self.assertIn("runner.os == 'Windows' && env.PARTITIONS != 8 && env.PARTITIONS != 10 && inputs.only == '' && steps.archive.outputs.ready == 'true'", WORKFLOW)
        self.assertEqual(WORKFLOW.count("role: verify"), 2)
        for role in ("producer", "worker"):
            self.assertEqual(WORKFLOW.count("role: " + role), 1)
        self.assertIn("unset KSCRIPT_CATALOG", WORKFLOW)
        self.assertIn("tools/starter_upgrade.py", WORKFLOW)
        policy = (Path(__file__).parents[1] / ".config/nextest.toml").read_text()
        exclusive = re.findall(r"test\(=([^)]*)\)", policy)
        self.assertEqual(len(exclusive), len(re.findall(r"^  - kscript::", config, re.M)))
        for test in exclusive:
            self.assertIn("::" + test + "\n", config)

    def test_original_standalone_builds_still_run_before_merge(self):
        self.assertEqual(WORKFLOW.count("KSCRIPT_TEST_BATCH_PROBES:"), 1)
        default = WORKFLOW.split("KSCRIPT_TEST_BATCH_PROBES:")[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'default' && steps.archive.outputs.ready == 'true'", default)
        self.assertIn("KSCRIPT_TEST_BATCH_PROBES: ${{ runner.os == 'Windows' && (github.event_name != 'push' || startsWith(github.ref, 'refs/heads/mergify/merge-queue/')) && '1' || '0' }}", WORKFLOW)
        self.assertIn("KSCRIPT_TEST_BATCH_NATIVE: ${{ (runner.os == 'macOS' || runner.os == 'Windows') && (github.event_name != 'push' || startsWith(github.ref, 'refs/heads/mergify/merge-queue/')) && '1' || '0' }}", WORKFLOW)

    def test_compile_time_paths_and_revision_must_match(self):
        # Exercise the workflow's decision on another runner without downloading an artifact.
        script = textwrap.dedent(WORKFLOW.split("<<'PYTHON'\n")[1].split("\n          PYTHON")[0])
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            target, output = root / "target", root / "output"
            (target / "archive").mkdir(parents=True)

            def layout(directory=target, revision="abc"):
                return revision + "\nrustc\n" + json.dumps({"target_directory": str(directory)}) + "\n"

            def ready(built, here):
                (target / "archive/layout.txt").write_text(built, encoding="utf-8")
                (target / "layout.txt").write_text(here, encoding="utf-8")
                output.write_text("", encoding="utf-8")
                subprocess.run([sys.executable, "-B", "-c", script], cwd=root, check=True,
                               env=dict(os.environ, GITHUB_OUTPUT=str(output)), capture_output=True)
                return output.read_text(encoding="utf-8").strip()

            self.assertEqual(ready(layout(), layout()), "ready=true")
            self.assertEqual(ready(layout(revision="def"), layout()), "")
            self.assertEqual(ready(layout(root / "elsewhere"), layout()), "")
            custom = layout(root / "custom")
            self.assertEqual(ready(custom, custom), "")

    def test_preflight_builds_source_prs_including_drafts_but_not_the_queue_copy(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/prebuild.yml").read_text()
        prefix = (root / ".mergify.yml").read_text().split("queue_branch_prefix: ")[1].splitlines()[0]
        guard = ("github.event.pull_request.head.repo.id == github.event.repository.id && "
                 f"!startsWith(github.head_ref, '{prefix}')")
        jobs = re.split(r"^  [a-z0-9-]+:\n", workflow.split("\njobs:\n")[1], flags=re.M)[1:]
        self.assertEqual(len(jobs), 6)
        for i, job in enumerate(jobs):
            expected = "&source-pr " + guard if i == 0 else "*source-pr"
            self.assertEqual(re.findall(r"^    if: (.+)$", job, re.M), [expected])

    def test_preflight_matches_all_suites_on_selected_platforms(self):
        root = Path(__file__).resolve().parents[1]
        workflows = root / ".github/workflows"
        caller = (workflows / "prebuild.yml").read_text()
        prebuild = (workflows / "prebuild-archive.yml").read_text()
        self.assertIn("github.event.pull_request.head.repo.id == github.event.repository.id", prebuild)
        self.assertIn("ref: ${{ github.event.pull_request.head.sha }}", prebuild)
        self.assertIn("cancel-in-progress: true", caller)
        self.assertIn("save-if: false", prebuild)
        producers = WORKFLOW.split("steps: &archive-steps", 1)[1].split("  frontend:", 1)[0]
        writers = [line.strip() for line in producers.splitlines() if "save-if:" in line]
        self.assertEqual(writers, [
            "save-if: ${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && "
            "matrix.suite == (runner.os == 'Windows' && 'host' || 'default') }}"
        ])
        self.assertIn("run-name: Scurry PR ${{ github.event.pull_request.number }} at ${{ github.sha }}", caller)
        self.assertEqual(WORKFLOW.count("preflight-merged: ${{ runner.environment == 'github-hosted' }}"), 3)
        self.assertNotIn("save-if: ${{", prebuild)
        self.assertIn("preflight: save", prebuild)
        self.assertIn("preflight-path: target/tests.tar.zst", prebuild)
        self.assertIn("""inputs.os == 'ubuntu-24.04' && '["default","host"]' || '["default","host","parallel"]'""", prebuild)
        self.assertIn("runs-on: ${{ inputs.os }}", prebuild)
        for platform, runner in (("linux", "ubuntu-24.04"), ("windows", "windows-2022"), ("macos", "macos-15")):
            file = f"prebuild-{platform}.yml"
            self.assertIn(f"uses: ./.github/workflows/{file}", caller)
            group = (workflows / file).read_text()
            self.assertIn(f"uses: ./.github/workflows/prebuild-archive.yml\n    with:\n      os: {runner}\n", group)
            self.assertNotIn("needs:", group)
            self.assertIn(f'"{runner}"', prebuild)
        producer = WORKFLOW.split("      - id: identity\n")[1].split("      - if: matrix.suite !=")[0]
        self.assertIn("!inputs.candidate", producer)
        self.assertIn("refs/heads/mergify/merge-queue/", producer)
        self.assertIn("github.ref != 'refs/heads/main'", producer)
        self.assertIn("steps.identity.outputs.key && 'restore' || 'off'", producer)
        self.assertIn("steps.identity.outputs.key && (matrix.suite == 'default' || runner.os == 'Windows')", producer)
        self.assertIn("preflight: restore", producer)
        self.assertEqual(producer.count("steps.preflight.outputs.preflight-hit != 'true'"), 4)
        for workflow, consumers in ((producer, 2), (prebuild, 1)):
            self.assertIn("'python' || 'python3' }} -I tools/archive_key.py ${{ matrix.suite }}", workflow)
            self.assertEqual(workflow.count("preflight-key: ${{ steps.identity.outputs.key }}"), consumers)
            self.assertEqual(re.findall(r"preflight-exclude: (.*)", workflow), ["site/locales"] * consumers)
        commands = r"run: (cargo nextest archive --locked .*)"
        builds = re.findall(commands, prebuild)
        builds.remove("cargo nextest archive --locked --archive-file target/tests.tar.zst "
                      "--features parallel-exec,host --bin kscript --test it")
        self.assertEqual(re.findall(commands, producer), builds)
        self.assertEqual(len(builds), 2)

    def test_windows_archive_cache_is_only_for_matching_hosted_main_builds(self):
        producer = WORKFLOW.split("steps: &archive-steps")[1].split("  archives-macos:")[0]
        gate, reuse = producer.split("- id: windows-key")[1].split("- id: windows-cache")
        for required in ("!inputs.candidate", "runner.os == 'Windows'", "runner.environment == 'github-hosted'",
                         "github.ref == 'refs/heads/main'", "github.event_name == 'push'",
                         "github.event_name == 'workflow_dispatch'", "steps.preflight.outputs.preflight-hit != 'true'"):
            self.assertIn(required, gate)
        self.assertIn("steps.windows-cache.outputs.cache-hit == 'true'", reuse)
        self.assertNotIn("restore-keys:", reuse)
        self.assertEqual(reuse.count("steps.verified.outputs.hit != 'true'"), 3)
        self.assertLess(reuse.index("id: verified"), reuse.index("Swatinem/rust-cache@"))
        self.assertIn("target/wrapper-tests.exe", reuse)
        self.assertLess(reuse.index("run: &test-layout"), reuse.index("uses: actions/upload-artifact@"))

    def test_windows_archive_binds_the_actual_revision_and_image(self):
        env = dict(RUNNER_OS="Windows", RUNNER_ARCH="X64", ImageVersion="2026.12.1",
                   ImageOS="win22", RUSTUP_TOOLCHAIN="1.95.0")

        def identity(revision="commit", suite="host", **change):
            return archive_key.windows_key(suite, {**env, **change},
                                           lambda cmd, text: revision if cmd[0] == "git" else "same")

        expected = identity()
        self.assertNotEqual(expected, identity("other"))
        self.assertNotEqual(expected, identity(suite="default"))
        for name in (*env, "WindowsSdkDir", "VCToolsVersion", "RUSTFLAGS", "KSCRIPT_TEST_DENY_WARNINGS"):
            self.assertNotEqual(expected, identity(**{name: "other"}))
        with self.assertRaises(ValueError):
            identity(ImageVersion="")

    def test_a_corrupt_or_different_archive_leaves_nothing_to_upload(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "tests.tar.zst"
            path.write_bytes(b"nextest")
            archive_key.store(root, "one")
            path.unlink()
            self.assertFalse(archive_key.restore(root, "two"))
            self.assertFalse(path.exists())
            self.assertTrue(archive_key.restore(root, "one"))
            self.assertEqual(path.read_bytes(), b"nextest")
            path.unlink()
            (root / "windows-cache/tests.tar.zst").write_bytes(b"corrupt")
            self.assertFalse(archive_key.restore(root, "one"))
            self.assertFalse(path.exists())

    def test_preflight_key_tracks_toolchain_metadata_and_build_environment(self):
        key = archive_key.key

        def fixture(change=()):
            def output(command, text):
                return "changed" if tuple(command[:len(change)]) == change and change else "current"
            return output

        identity = key("host", {}, fixture())
        self.assertNotEqual(key("default", {}, fixture()), identity)
        self.assertNotEqual(key("parallel", {}, fixture()), identity)
        with self.assertRaises(ValueError):
            key("invalid", {}, fixture())
        self.assertEqual(key("host", {"GITHUB_SHA": "other"}, fixture()), identity)
        for command in (("rustc",), ("cargo", "-vV"), ("cargo", "nextest"), ("cargo", "metadata")):
            self.assertNotEqual(key("host", {}, fixture(command)), identity)
        for name in ("CARGO_PROFILE_DEV_DEBUG", "KSCRIPT_FAST_TARGET", "RUSTFLAGS",
                     "KSCRIPT_CATALOGUE_PUBLIC_KEY", "KSCRIPT_CATALOG", "CARGO_TARGET_DIR"):
            self.assertNotEqual(key("host", {name: "different"}, fixture()), identity)
