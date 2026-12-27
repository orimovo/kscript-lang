"""The shared nextest build must cover the same targets as a local build."""

import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest


WORKFLOW = (Path(__file__).resolve().parents[1] / ".github/workflows/tests.yml").read_text(encoding="utf-8")


class TestArchives(unittest.TestCase):
    def test_archive_has_the_same_targets_and_unfiltered_partitions(self):
        producer, tests = WORKFLOW.split("\n  archives:\n")[1].split("\n  frontend:\n")
        partition = "--no-fail-fast --partition count:${{ matrix.shard }}/${{ env.PARTITIONS }}"
        local = "run: cargo nextest run --locked " + partition
        shared = "run: cargo nextest archive --locked --archive-file target/tests.tar.zst"
        targets = [line.strip()[len(local):] for line in tests.splitlines() if line.strip().startswith(local)]
        archive = [line.strip()[len(shared):] for line in producer.splitlines() if line.strip().startswith(shared)]
        self.assertEqual(len(targets), 2)
        self.assertEqual(targets, archive)
        self.assertIn("run: &run-archive cargo nextest run --archive-file target/archive/tests.tar.zst "
                      "--extract-to . --extract-overwrite " + partition + "\n", tests)
        self.assertIn("run: *run-archive", tests)

    def test_only_host_archives_use_the_optimised_cli_and_shared_site(self):
        producer, tests = WORKFLOW.split("\n  archives:\n")[1].split("\n  frontend:\n")
        self.assertEqual(WORKFLOW.count("RUSTC_WORKSPACE_WRAPPER:"), 1)
        compile_cli = producer.split("RUSTC_WORKSPACE_WRAPPER:")[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'host'", compile_cli)
        self.assertEqual(WORKFLOW.count("KSCRIPT_TEST_DOCS_DIR:"), 2)
        share = tests.rsplit("KSCRIPT_TEST_DOCS_DIR:", 1)[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'host'", share)
        self.assertIn("steps.archive.outputs.ready == 'true'", share)
        self.assertIn("KSCRIPT_REQUIRE_RELEASED_CATALOGUE", share)

    def test_each_suite_waits_only_for_its_own_archives(self):
        for suffix, system in (("", "ubuntu-24.04"), ("-macos", "macos-15"),
                               ("-windows", "windows-2022"), ("-default", None)):
            producer = WORKFLOW.split(f"\n  archives{suffix}:\n")[1].split("\n\n")[0]
            consumer = WORKFLOW.split(f"\n  frontend{suffix}:\n")[1].split("\n\n")[0]
            for job in (producer, consumer):
                if system:
                    self.assertIn(f"contains(fromJSON(inputs.os), '{system}')", job)
                    self.assertIn(f"os: [{system}]", job)
                    self.assertIn("suite: [host]", job)
                else:
                    self.assertIn("os: ${{ fromJSON(inputs.os) }}", job)
                    self.assertIn("suite: [default]", job)
                self.assertIn("fail-fast: false", job)
            if suffix:
                self.assertIn(f"needs: archives{suffix}\n", consumer)
                self.assertIn("if: inputs.archives && !inputs.docs && inputs.only == ''", producer)
            else:
                self.assertNotIn("needs:", consumer)
                self.assertIn("!inputs.docs && inputs.only == ''", producer)
                self.assertIn("github.run_attempt == '1'", consumer)
                self.assertIn("SECONDS < 360", consumer)
                self.assertLess(consumer.index("run: &parallel-tests"), consumer.index("gh api"))
                self.assertIn("inputs.only == '' && (inputs.archives ||", consumer)
            self.assertIn("!cancelled() && !inputs.docs", consumer)
            if suffix:
                self.assertIn("steps: *archive-steps", producer)
                self.assertIn("steps: *frontend-steps", consumer)
            if suffix == "-default":
                self.assertIn("!cancelled() && !inputs.docs && inputs.only == ''", consumer)
            elif suffix == "-macos":
                self.assertIn("shard: ${{ fromJSON(inputs.of == 4 && '[1, 2, 3, 4, 5, 6]' || inputs.shards) }}", consumer)
                self.assertIn("inputs.of == 4 && (matrix.os == 'macos-15' || matrix.suite == 'default') && 6 || inputs.of", WORKFLOW)
            elif suffix == "-windows":
                self.assertIn("shard: ${{ fromJSON(inputs.of == 4 && inputs.archives && '[1, 2, 3, 4, 5, 6, 7, 8]' || inputs.shards) }}", consumer)
            else:
                self.assertIn("inputs.only != '' && inputs.shards || '[1, 2, 3, 4, 5, 6, 7, 8]'", consumer)
                self.assertIn("matrix.os == 'ubuntu-24.04' && matrix.suite == 'host' && inputs.only == '' && 8", WORKFLOW)
                self.assertIn('-B tools/host_shards.py ${{ matrix.shard }} ${{ env.PARTITIONS }}', consumer)
        self.assertIn("shared-key: frontend-frontend", WORKFLOW.split("\n  frontend:\n")[1].split("\n\n")[0])

    def test_weighted_host_workers_use_the_same_planner_on_fallback(self):
        self.assertIn("inputs.of == 4 && matrix.os == 'windows-2022' && matrix.suite == 'host' && inputs.archives && 8", WORKFLOW)
        planner = WORKFLOW.split(" -B tools/host_shards.py")[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'host' && inputs.only == '' && env.PARTITIONS == 8", planner)
        self.assertIn("KSCRIPT_REQUIRE_RELEASED_CATALOGUE", planner)
        self.assertIn("KSCRIPT_TEST_BATCH_NATIVE", planner)
        self.assertIn("KSCRIPT_TEST_DOCS_DIR", planner)
        self.assertNotIn("shell: bash", planner)
        command = WORKFLOW.split(" -B tools/host_shards.py")[1].split("      # Every target")[0]
        self.assertIn("--archive-file target/archive/tests.tar.zst", command)
        self.assertIn('--locked --features "host,lsp,mcp,fmt,debug,ide,fast-build" --bins --tests', command)
        self.assertEqual(WORKFLOW.count("env.PARTITIONS != 8 && steps.archive.outputs.ready"), 2)

    def test_extra_partitions_cover_each_default_suite_once(self):
        default = WORKFLOW.split("\n  frontend-default:\n")[1].split("\n\n")[0]
        self.assertIn("inputs.of == 4 && matrix.os == 'windows-2022' && "
                      "matrix.suite == 'default' && 7 ||", WORKFLOW)
        full = re.search(r"shard: .*fromJSON\(inputs.of == 4 && '(.+)' \|\| inputs.shards\)", default)
        shards = json.loads(full[1])
        excluded = re.findall(r"- \{os: (.*?), shard: (\d+)\}", default)
        for system, count in (("ubuntu-24.04", 6), ("macos-15", 6), ("windows-2022", 7)):
            selected = [i for i in shards if (system, str(i)) not in excluded]
            self.assertEqual(selected, list(range(1, count + 1)))
        self.assertEqual(WORKFLOW.count("matrix.suite == 'default' && matrix.shard == env.PARTITIONS"), 2)
        self.assertIn("matrix.suite == 'default' && matrix.shard == 2", WORKFLOW)

    def test_parallel_build_and_lint_run_once_per_selected_platform(self):
        frontend, parallel = WORKFLOW.split("\n  frontend:\n")[1].split("\n  parallel:\n")
        parallel = parallel.split("\n  documents:\n")[0]
        for shard, command in ((1, "workspace-lint"), (2, "parallel-tests")):
            self.assertIn(f"matrix.shard == {shard} && inputs.only == '' && runner.os == 'Linux'\n"
                          f"        run: &{command} ", frontend)
            self.assertEqual(parallel.count(f"run: *{command}"), 1)
        self.assertNotIn("needs:", parallel)
        self.assertIn("!inputs.docs && inputs.only == ''", parallel)
        self.assertIn("contains(fromJSON(inputs.os), 'windows-2022') || contains(fromJSON(inputs.os), 'macos-15')", parallel)
        self.assertIn("os: ${{ fromJSON(inputs.os) }}\n        suite: [parallel]\n        exclude:\n          - os: ubuntu-24.04", parallel)
        self.assertIn("fail-fast: false", parallel)

    def test_original_standalone_builds_still_run_before_merge(self):
        self.assertEqual(WORKFLOW.count("KSCRIPT_TEST_BATCH_PROBES:"), 1)
        default = WORKFLOW.split("KSCRIPT_TEST_BATCH_PROBES:")[0].rsplit("- if:", 1)[1]
        self.assertIn("matrix.suite == 'default' && steps.archive.outputs.ready == 'true'", default)
        self.assertIn("KSCRIPT_TEST_BATCH_PROBES: ${{ runner.os == 'Windows' && '1' || '0' }}", WORKFLOW)
        self.assertIn("KSCRIPT_TEST_BATCH_NATIVE: ${{ (runner.os == 'macOS' || runner.os == 'Windows') && '1' || '0' }}", WORKFLOW)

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
