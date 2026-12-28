import os
import re
import subprocess
import tempfile
import textwrap
from pathlib import Path
import unittest

from check import (check_catalogue_pins, check_doc, check_feature_tests, check_gate_names, check_rust_cache,
                   check_shared_tests, check_suggestions, check_test_modules, check_test_filters, check_workspace_tests,
                   check_document_tests)


class MarkdownChecks(unittest.TestCase):
    def validate(self, body):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            doc = root / "index.md"
            doc.write_text(body, encoding="utf-8")
            check_doc(doc, root)

    def test_link_and_example(self):
        self.validate("[local](index.md)\n```kscript\n[example](missing)\n```")

    def test_missing_file(self):
        with self.assertRaisesRegex(ValueError, "invalid local link"):
            self.validate("[missing](missing.md)")

    def test_unclosed_fence(self):
        with self.assertRaisesRegex(ValueError, "unclosed"):
            self.validate("```kscript")

    def test_malformed_manifest(self):
        with self.assertRaises(ValueError):
            self.validate("```json\n{bad}\n```")


class SuggestionChecks(unittest.TestCase):
    def test_tracking_and_evidence(self):
        body = "**0 of 1 implemented**\n| 1 | Name | Proposed | 2 | Try it |\n## 1. Name"
        check_suggestions(body)
        for broken in (body.replace("0 of", "1 of"), body.replace("## 1.", "## 2."),
                       body.replace("Proposed", "Unknown"), body.replace("Proposed", "Implemented")):
            with self.assertRaises(ValueError):
                check_suggestions(broken)


class ImplementedSuggestionChecks(unittest.TestCase):
    def body(self, evidence):
        return f"**1 of 1 implemented**\n| 1 | Name | Implemented | 2 | {evidence} |\n## 1. Name"

    def test_implemented_needs_code_and_measurement_links(self):
        check_suggestions(self.body("[code](src/a.rs) [bench](benchmarks/b.py)"))
        check_suggestions(self.body("[test](tests/t.rs) [data](evidence/x/y.json)"))
        for broken in ("no links", "[code](src/a.rs)", "[bench](benchmarks/b.py)"):
            with self.subTest(broken), self.assertRaises(ValueError):
                check_suggestions(self.body(broken))


class FeatureTestChecks(unittest.TestCase):
    def test_ci_runs_every_test_target_with_the_host_features(self):
        step = "      - run: cargo nextest run --locked --features host,lsp "
        with tempfile.TemporaryDirectory() as tmp:
            workflow = Path(tmp) / "tests.yml"
            offline = step + "--test catalogue\n"
            workflow.write_text(offline + step + "--bins --tests\n", encoding="utf-8")
            check_feature_tests(workflow)
            for broken in ("--test catalogue --test make", "--bins --tests --test make", "--tests",
                           "--bins --tests -E 'test(/^cli::/)'", "--bins --tests cli::"):
                workflow.write_text(offline + step + broken + "\n", encoding="utf-8")
                with self.subTest(broken), self.assertRaises(ValueError):
                    check_feature_tests(workflow)


class WorkspaceTestChecks(unittest.TestCase):
    def test_every_crate_with_tests_has_a_run(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest, workflow = root / "Cargo.toml", root / "tests.yml"
            manifest.write_text('[workspace]\nmembers = ["plain", "tested"]\n', encoding="utf-8")
            for crate, source in (("plain", "fn a() {}"), ("tested", "#[test]\nfn a() {}")):
                (root / crate / "src").mkdir(parents=True)
                (root / crate / "Cargo.toml").write_text(f'[package]\nname = "x-{crate}"\n', encoding="utf-8")
                (root / crate / "src/lib.rs").write_text(source, encoding="utf-8")
            step = "      - run: cargo nextest run --locked"
            workflow.write_text(step + " -p x-tested\n", encoding="utf-8")
            check_workspace_tests(manifest, workflow)
            for broken in ("", " -p x-tested -E 'test(a)'", " -p x-tested-too", " -p x-plain"):
                workflow.write_text(step + broken + "\n", encoding="utf-8")
                with self.subTest(broken), self.assertRaises(ValueError):
                    check_workspace_tests(manifest, workflow)


class SharedTestChecks(unittest.TestCase):
    CALL = "jobs:\n  tests:\n    uses: ./.github/workflows/tests.yml\n    with:\n      shards: {}\n      of: {}\n"

    def check(self, ci, branch, other="jobs:\n"):
        with tempfile.TemporaryDirectory() as tmp:
            for name, text in (("ci.yml", ci), ("branch.yml", branch), ("docs.yml", other)):
                (Path(tmp) / name).write_text(text, encoding="utf-8")
            check_shared_tests(Path(tmp))

    def test_every_caller_runs_every_shard(self):
        full = self.CALL.format("'[1, 2, 3]'", 3)
        either = self.CALL.format("${{ inputs.tests && '[1]' || '[1, 2]' }}", "${{ inputs.tests && 1 || 2 }}")
        self.check(full, full)
        self.check(full, either)
        self.check(full + "      docs: ${{ needs.platforms.outputs.docs == 'true' }}\n", full)
        for name, ci, branch in (
                ("a shard is missing", self.CALL.format("'[1, 3]'", 3), full),
                ("the last shard is missing", full, self.CALL.format("'[1, 2]'", 3)),
                ("one of two lists is short", full, either.replace("&& 1 || 2", "&& 1 || 3")),
                ("no list", self.CALL.format("${{ inputs.shards }}", 3), full),
                ("ci.yml tests nothing", "jobs:\n", full),
                ("ci.yml picks tests", full + "      only: word\n", full),
                ("ci.yml may skip the tests", full + "    if: false\n", full),
                ("ci.yml always runs documents alone", full + "      docs: true\n", full),
                ("another run tests documents alone", full, full + "      docs: true\n")):
            with self.subTest(name), self.assertRaises(ValueError):
                self.check(ci, branch)
        with self.assertRaises(ValueError):
            self.check(full, full, full)


class DocumentTestChecks(unittest.TestCase):
    """A change to documents only runs the tests that read them."""

    def test_every_module_that_reads_documents_is_run(self):
        with tempfile.TemporaryDirectory() as tmp:
            tests, workflow = Path(tmp) / "tests", Path(tmp) / "tests.yml"
            (tests / "mcp").mkdir(parents=True)
            (tests / "plain.rs").write_text('// see docs/a.md\nlet x = "set it as docs/a.md says";', encoding="utf-8")
            (tests / "reads.rs").write_text('include_str!("../docs/a.md")', encoding="utf-8")
            (tests / "mcp/server.rs").write_text('json!({"page": "guide/language"})', encoding="utf-8")
            step = ("jobs:\n  frontend:\n    steps: []\n  documents:\n    steps:\n"
                    "      - run: cargo nextest run --test it -E 'test(/^({})::/)'\n")
            workflow.write_text(step.format("mcp|reads"), encoding="utf-8")
            check_document_tests(tests, workflow)
            for broken in (step.format("mcp"), step.format("reads"), "jobs:\n  frontend:\n    steps: []\n"):
                workflow.write_text(broken, encoding="utf-8")
                with self.subTest(broken), self.assertRaises(ValueError):
                    check_document_tests(tests, workflow)


class GateNameChecks(unittest.TestCase):
    def test_only_ci_reports_the_required_check(self):
        gate, other = "jobs:\n  ci-ok:\n    if: always()\n", "jobs:\n  tests:\n    name: quick\n"
        with tempfile.TemporaryDirectory() as tmp:
            ci, branch = Path(tmp) / "ci.yml", Path(tmp) / "branch.yml"
            ci.write_text(gate, encoding="utf-8")
            branch.write_text(other, encoding="utf-8")
            check_gate_names(Path(tmp))
            for broken in (gate, "jobs:\n  'ci-ok':\n", "jobs:\n  required:\n", other.replace("quick", "ci-ok"),
                           other.replace("quick", "'ci-ok'"), other.replace("quick", "${{ inputs.name }}"),
                           other.replace("quick", ">-\n      ci-ok"), other.replace("quick", "")):
                branch.write_text(broken, encoding="utf-8")
                with self.subTest(broken), self.assertRaises(ValueError):
                    check_gate_names(Path(tmp))
            # Written so that the job is not two spaces in, or its name not after a plain `name:`.
            for broken in ("jobs:\n    ci-ok:\n        if: always()\n", "jobs: {ci-ok: {runs-on: x}}\n",
                           other.replace("name: quick", '"name": ci-ok'), other.replace("quick", "CI-OK"),
                           other.replace("name: quick", '"name": ${{ inputs.name }}'), "jobs:\n\ttests:\n"):
                branch.write_text(broken, encoding="utf-8")
                with self.subTest(broken), self.assertRaises(ValueError):
                    check_gate_names(Path(tmp))
            branch.write_text("# as ci-ok does\n" + other + "    steps: [] # not ci-ok\n", encoding="utf-8")
            check_gate_names(Path(tmp))
            branch.write_text(other, encoding="utf-8")
            hidden = Path(tmp) / "more.yaml"
            hidden.write_text(gate, encoding="utf-8")
            with self.assertRaises(ValueError):
                check_gate_names(Path(tmp))
            hidden.unlink()
            check_gate_names(Path(tmp))
            ci.write_text(other, encoding="utf-8")
            with self.assertRaises(ValueError):
                check_gate_names(Path(tmp))


class TestModuleChecks(unittest.TestCase):
    def test_every_test_file_is_declared(self):
        with tempfile.TemporaryDirectory() as tmp:
            tests = Path(tmp)
            manifest = tests / "Cargo.toml"
            manifest.write_text("autotests = false\n", encoding="utf-8")
            (tests / "main.rs").write_text("mod first;\n", encoding="utf-8")
            (tests / "first.rs").write_text("", encoding="utf-8")
            check_test_modules(tests, manifest)
            (tests / "second.rs").write_text("", encoding="utf-8")
            with self.assertRaises(ValueError):
                check_test_modules(tests, manifest)
            (tests / "second.rs").unlink()
            (tests / "main.rs").write_text("#[cfg(any())]\nmod first;\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                check_test_modules(tests, manifest)
            (tests / "main.rs").write_text("mod first;\n", encoding="utf-8")
            manifest.write_text("", encoding="utf-8")
            with self.assertRaises(ValueError):
                check_test_modules(tests, manifest)


class TestFilterChecks(unittest.TestCase):
    def test_filtered_modules_must_exist(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "first.rs").write_text("", encoding="utf-8")
            workflow = root / "ci.yml"
            for good in ("--test it -- first::\n", "-E 'test(/^first::/)'\n", "-E 'test(/^(first)::/)'\n"):
                workflow.write_text(good, encoding="utf-8")
                check_test_filters(root, root)
            for broken in ("--test it -- first:: gone::\n", "-E 'test(/^(first|gone)::/)'\n"):
                workflow.write_text(broken, encoding="utf-8")
                with self.subTest(broken), self.assertRaises(ValueError):
                    check_test_filters(root, root)


class RustCacheChecks(unittest.TestCase):
    def test_every_cache_step_keeps_the_shared_cargo_bin(self):
        step = "      - uses: Swatinem/rust-cache@abc # v2\n        with:\n          key: a\n"
        safe = step + "          cache-bin: 'false'\n"
        other = "      - name: next\n        run: echo\n"
        with tempfile.TemporaryDirectory() as tmp:
            workflow = Path(tmp) / "ci.yml"
            workflow.write_text(safe + other + safe, encoding="utf-8")
            check_rust_cache(Path(tmp))
            for name, broken in (
                ("unset", safe + other + step),
                ("true", step + "          cache-bin: 'true'\n"),
                ("set on another step", step + other + "          cache-bin: 'false'\n"),
            ):
                workflow.write_text(broken, encoding="utf-8")
                with self.subTest(name), self.assertRaises(ValueError):
                    check_rust_cache(Path(tmp))


class CatalogueChecks(unittest.TestCase):
    def test_service_and_soak_preflight_keep_local_builds(self):
        root = Path(__file__).resolve().parents[1] / ".github/workflows"
        service = (root / "library-service.yml").read_text()
        save = (root / "prebuild-linux.yml").read_text()
        restore = (root / "ci-benchmarks.yml").read_text().split("\n  soak-build:")[1].split("\n  soak:")[0]
        self.assertIn("service-linux-x64-rust-1.95.0-release-v2-${{ steps.inputs.outputs.key || steps.main.outputs.commit }}", service)
        self.assertIn("preflight-key: *service-key", service)
        self.assertIn("steps.service.outputs.preflight-hit != 'true'", service)
        self.assertIn("if: inputs.preflight != 'save'", service)
        self.assertIn("!inputs.candidate", restore)
        self.assertEqual(restore.count("steps.soak.outputs.preflight-hit != 'true'"), 3)
        for workflow in (save, restore):
            self.assertIn("preflight-key: soak-host-fast-build-musl", workflow)
            self.assertIn("cargo build --locked --release --features host,fast-build --bin kscript", workflow)

    def test_each_service_part_uses_the_build_from_the_same_run(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        build = (workflows / "library-service.yml").read_text(encoding="utf-8")
        tests = (workflows / "compatibility.yml").read_text(encoding="utf-8")
        ci = (workflows / "ci-package-x64.yml").read_text(encoding="utf-8")
        self.assertIn("commit: ${{ steps.main.outputs.commit }}", build)
        self.assertIn("id: main", build)
        self.assertIn("ref: refs/heads/main", build)
        self.assertIn("name: library-service-${{ github.run_attempt }}", build)
        for workflow in (ci, tests):
            self.assertIn("uses: ./.github/workflows/library-service.yml", workflow)
            self.assertNotIn("services/Cargo.toml", workflow)
        for workflow in (tests.split("\n  optimised-native:\n")[0], build):
            self.assertNotIn("actions/cache", workflow)
        self.assertIn("needs: [package-linux-dev, library-service]", ci)
        self.assertIn("needs.package-linux-dev.result == 'success'", ci)
        matrix, linux = ci.split("\n  package:\n")[1].split("\n  package-linux-dev:\n")
        self.assertIn("- {os: ubuntu-24.04, profile: dev}", matrix)
        self.assertIn("steps: &package-steps", matrix)
        producer = linux.split("\n  library-service:\n")[0]
        self.assertIn("os: [ubuntu-24.04]\n        profile: [dev]", producer)
        self.assertIn("steps: *package-steps", producer)
        self.assertIn("service-commit: ${{ needs.library-service.outputs.commit }}", ci)
        self.assertIn("service-attempt: ${{ needs.library-service.outputs.attempt }}", ci)
        self.assertIn("name: library-service-${{ inputs.service-attempt || needs.library-service.outputs.attempt }}", tests)

    def test_package_workers_prepare_early_and_require_their_own_producers(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        gate = (workflows / "ci.yml").read_text().split("\n  ci-ok:\n")[1]
        ci = (workflows / "ci-package-x64.yml").read_text() + (workflows / "ci-package-macos.yml").read_text()
        for name in ("package", "package-linux-dev", "package-linux-minimal", "macos-binaries"):
            self.assertIn(f'"{name}"', gate)
        jobs = {}
        for name in ("package-install", "package-growth", "package-attacks", "package-windows-attacks", "package-macos"):
            job = jobs[name] = ci.split("\n  " + name + ":\n")[1].split("\n\n")[0]
            self.assertIn(f'"{name}"', gate)
            self.assertNotIn("needs:", job)
            self.assertIn("actions: read", job)
            if name == "package-windows-attacks":
                self.assertIn("'windows-2022'", job)
                self.assertIn("steps: *attack-steps", job)
                self.assertIn("fail-fast: false", job)
                self.assertIn("programs: [build, vm]", job)
                shared = jobs["package-attacks"]
                self.assertIn("programs: [build, static, vm, native-main, native-plain]", shared)
                self.assertIn("--production target/minimal/kscript", shared)
                continue
            if name != "package-macos":
                self.assertIn("inputs.docs != 'true'", job)
            self.assertLess(job.index("tools/catalogue.py"), job.index("scurry/wait-artifacts@"))
            self.assertLess(job.index("scurry/wait-artifacts@"), job.index("actions/download-artifact@"))
            self.assertEqual(job.count("producers:"), job.count("scurry/wait-artifacts@"))
        install = jobs["package-install"]
        self.assertLess(install.index("names: package-${{ matrix.os }}-dev"), install.index("Package developer tools"))
        self.assertLess(install.index("Package developer tools"), install.index("names: package-${{ matrix.os }}-production"))
        self.assertIn("package (ubuntu-24.04, static)", install)
        self.assertIn("package-linux-minimal (ubuntu-24.04, minimal)", jobs["package-attacks"])
        for job in (install, jobs["package-attacks"]):
            for producer in ("package-linux-dev (ubuntu-24.04, dev)", "package (windows-2022, dev)",
                             "package (windows-2022, minimal)"):
                self.assertIn(producer, job)
        growth = jobs["package-growth"]
        self.assertIn("half: [0, 1]", growth)
        self.assertIn("--half ${{ matrix.half }}", growth)
        self.assertIn("!cancelled() && matrix.half == 0", growth)
        self.assertIn("name: growth-${{ matrix.half }}", growth)
        self.assertLess(growth.index("package: valgrind"), growth.index("names: package-ubuntu-24.04-dev"))

    def test_linux_cli_checks_need_the_two_linux_clis_and_install_uses_the_static_archive(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        ci = (workflows / "ci-package-x64.yml").read_text()
        self.assertIn("profile: [minimal, dev, static]", ci)
        self.assertIn("- {os: ubuntu-24.04, profile: minimal}", ci)
        self.assertIn("- {os: windows-2022, profile: static}", ci)
        self.assertIn("os: [ubuntu-24.04]\n        profile: [minimal]", ci)
        self.assertIn("programs: [build, static, vm, native-main, native-plain]", ci)
        for entry in ("main", "plain"):
            self.assertIn(f"matrix.programs == 'native-{entry}' && 'native --entry {entry}'", ci)
        self.assertIn("programs: [build, vm]", ci)
        self.assertEqual(ci.count("name: package-${{ matrix.os }}-production"), 2)
        self.assertEqual(ci.count("name: package-${{ matrix.os }}-minimal"), 2)
        gate = (workflows / "ci.yml").read_text().split("\n  ci-ok:\n")[1]
        for job in ("package-linux-minimal", "package-linux-dev", "package-attacks", "package-windows-attacks"):
            self.assertIn(job, gate)

    def test_only_standalone_hosts_use_the_fast_release_settings(self):
        workflow = (Path(__file__).resolve().parents[1] / ".github/workflows/compatibility.yml").read_text(encoding="utf-8")
        before, rest = workflow.split("\n  ecosystem-host:\n")
        linux, rest = rest.split("\n  platform-host:\n")
        platforms, after = rest.split("\n  ecosystem:\n")
        self.assertIn("- &compat-host", linux)
        self.assertIn("cargo build --locked --release --features host,debug,ide,mcp,fast-build --bins", linux)
        self.assertIn("CARGO_PROFILE_RELEASE_LTO: 'off'", linux)
        self.assertIn("- *compat-host", platforms)
        self.assertNotIn("CARGO_PROFILE_", before + after)
        for producer in (linux, platforms):
            self.assertIn("!inputs.cli && !inputs.pinned-only", producer)

    def test_optimised_native_tests_run_on_one_of_the_weekly_schedules(self):
        workflow = (Path(__file__).resolve().parents[1] / ".github/workflows/compatibility.yml").read_text(encoding="utf-8")
        triggers = workflow.split("\non:\n")[1].split("\n  workflow_dispatch:")[0]
        self.assertNotIn("push:", triggers)
        # Together the two schedules run every night, and no night twice.
        self.assertEqual(re.findall(r'- cron: "(.*)"', triggers), ["17 3 * * 1-6", "17 3 * * 0"])
        job = workflow.split("\n  optimised-native:\n")[1].split("strategy:")[0]
        self.assertIn("github.event.schedule == '17 3 * * 0' || github.event_name == 'workflow_dispatch' && !inputs.catalogue_only", job)

    def test_only_a_run_with_the_optimised_tests_closes_their_issue(self):
        workflows = Path(__file__).resolve().parents[1] / ".github/workflows"
        tested = (workflows / "compatibility.yml").read_text(encoding="utf-8")
        published = (workflows / "compatibility-publish.yml").read_text(encoding="utf-8")
        condition = "github.event.schedule == '17 3 * * 0' || github.event_name == 'workflow_dispatch' && !inputs.catalogue_only"
        marked = "Catalogue compatibility with optimised-native"
        self.assertIn(f"run-name: ${{{{ ({condition}) && '{marked}' || 'Catalogue compatibility' }}}}\n", tested)
        self.assertIn("RUN_TITLE: ${{ github.event.workflow_run.display_title }}\n", published)
        report = published.split("\n  report:\n")[1].split("\n  raise:\n")[0]
        script = textwrap.dedent(report.split("run: |\n")[1])
        self.assertNotIn("${{", script)
        nightly = "Library catalogue compatibility is failing"
        optimised = nightly + " with optimised native tests"
        # Issue 1 is the nightly one and issue 2 the optimised one.
        stub = f'''gh() {{
          if [[ "$2" == list ]]; then
            case "$6" in 'in:title "{nightly}"') echo 1 ;; 'in:title "{optimised}"') echo 2 ;; esac
          else echo "$2 $3 $4" >> calls; fi
        }}
        '''
        for title, result, expected in (
            ("Catalogue compatibility", "success", ["close 1 --comment"]),
            ("Catalogue compatibility", "failure", ["comment 1 --body"]),
            (marked, "success", ["close 1 --comment", "close 2 --comment"]),
            (marked, "failure", ["comment 2 --body"]),
        ):
            with self.subTest(title=title, result=result), tempfile.TemporaryDirectory() as tmp:
                env = dict(os.environ, RUN_TITLE=title, RESULT=result, RUN="run", NEWEST="catalog/1.1")
                subprocess.run(["bash", "-c", stub + script], cwd=tmp, env=env, check=True)
                self.assertEqual((Path(tmp) / "calls").read_text().splitlines(), expected)

    def test_library_revision_must_be_a_commit_from_main(self):
        workflow = (Path(__file__).resolve().parents[1] / ".github/workflows/compatibility.yml").read_text(encoding="utf-8")
        consumer = workflow.split("\n  ecosystem:\n")[1].split("\n      - uses: actions/download-artifact@")[0]
        self.assertIn("ref: refs/heads/main", consumer)
        self.assertNotIn("ref: ${{ needs.library-service.outputs.commit }}", consumer)
        self.assertIn("LIBRARIES_COMMIT: ${{ inputs.service-commit || needs.library-service.outputs.commit }}", consumer)
        script = textwrap.dedent(consumer.split("run: |\n")[-1])
        with tempfile.TemporaryDirectory() as tmp:
            def git(*args):
                return subprocess.check_output(["git", *args], cwd=tmp, text=True, stderr=subprocess.PIPE).strip()

            def commit(name):
                git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                    "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", name)
                return git("rev-parse", "HEAD")

            git("init", "--template=", "-b", "main")
            earlier = commit("previous")
            git("switch", "-c", "other")
            other = commit("outside main")
            git("switch", "main")
            tip = commit("current")
            for revision in ("", "main", earlier[:12], "f" * 40, other, git("rev-parse", "HEAD^{tree}"), tip, earlier):
                with self.subTest(revision=revision):
                    git("switch", "main")
                    result = subprocess.run(["bash", "-c", script], cwd=tmp, capture_output=True,
                                            env=dict(os.environ, LIBRARIES_COMMIT=revision))
                    valid = revision in (earlier, tip)
                    self.assertEqual(result.returncode == 0, valid, result.stderr)
                    self.assertEqual(git("rev-parse", "HEAD"), revision if valid else tip)

    def test_workflows_select_the_catalogue_by_tag_and_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pin = root / "catalogue.json"
            pin.write_text('{"tag": "catalog/45.1", "sha256": "' + "a" * 64 + '"}', encoding="utf-8")
            fetch = "      - run: python3 -B tools/catalogue.py fetch --output target\n"
            for name in ("ci.yml", "ci-package-x64.yml", "ci-package-arm64.yml", "ci-package-macos.yml", "release.yml", "docs.yml"):
                (root / name).write_text(fetch, encoding="utf-8")
            (root / "compatibility.yml").write_text(
                "        with:\n          repository: orimovo/kscript-libraries\n          ref: refs/heads/main\n",
                encoding="utf-8")
            check_catalogue_pins(root, pin)
            # Reuse exactly what this run checked out from libraries main.
            shared = (Path(__file__).resolve().parents[1] / ".github/workflows/compatibility.yml").read_text(encoding="utf-8")
            (root / "compatibility.yml").write_text(shared, encoding="utf-8")
            (root / "library-service.yml").write_text("repository: orimovo/kscript-libraries\n  ref: refs/heads/main\n",
                                                      encoding="utf-8")
            check_catalogue_pins(root, pin)
            for name, broken in (
                    ("compatibility.yml", shared.replace("ref: refs/heads/main", "ref: other")),
                    ("compatibility.yml", shared.replace("ref: refs/heads/main", "ref: ${{ needs.library-service.outputs.commit }}")),
                    ("library-service.yml", "repository: orimovo/kscript-libraries\n  ref: ${{ inputs.ref }}"),
                    ("ci.yml", fetch + shared),
                    ("ci.yml", fetch + "  - uses: orimovo/kscript-libraries/.github/actions/catalog@" + "a" * 40),
                    ("docs.yml", fetch + "repository: orimovo/kscript-libraries\n  ref: " + "a" * 40),
                    ("compatibility.yml", "repository: orimovo/kscript-libraries\n  ref: " + "a" * 40),
                    ("ci-package-arm64.yml", "no fetch"),
                    ("release.yml", "no fetch")):
                original = (root / name).read_text(encoding="utf-8")
                (root / name).write_text(broken, encoding="utf-8")
                with self.subTest(name), self.assertRaises(ValueError):
                    check_catalogue_pins(root, pin)
                (root / name).write_text(original, encoding="utf-8")
            pin.write_text('{"tag": "main", "sha256": "' + "a" * 64 + '"}', encoding="utf-8")
            with self.assertRaises(ValueError):
                check_catalogue_pins(root, pin)
