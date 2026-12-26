"""Offline repository checks and optional legacy KScript compatibility tests."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import unittest

import failed_tests
import parity

ROOT = Path(__file__).resolve().parents[1]
CASES = {
    "email": (0, "example.com"),
    "flags": (0, "silent"),
    "conflict": (3, "4:27: Argument: @change() takes add: or remove:, not both."),
}


def check_doc(path, root):
    fence = None
    width = 0
    lines = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.startswith("```"):
            if fence is None:
                width = len(line) - len(line.lstrip("`"))
                fence = line[width:].strip()
                lines = []
            elif line.rstrip() == "`" * width:
                if fence == "json":
                    json.loads("\n".join(lines))
                fence = None
            else:
                lines.append(line)
        elif fence is not None:
            lines.append(line)
        else:
            for target in re.findall(r"\]\(([^)]+)\)", line):
                if target.startswith(("https://", "http://", "#")):
                    continue
                dest = (path.parent / target.split("#")[0]).resolve()
                if not dest.is_relative_to(root) or not dest.is_file():
                    raise ValueError(f"{path}:{number}: invalid local link {target}")
    if fence is not None:
        raise ValueError(f"{path}: unclosed code fence")


def check_suggestions(body):
    headings = re.findall(r"^## (\d+)\. ", body, re.M)
    entries = re.findall(r"^\| (\d+) \| [^|]+ \| ([^|]+?) \| [^|]+ \| (.*) \|$", body, re.M)
    if not headings or len(set(headings)) != len(headings) or [e[0] for e in entries] != headings:
        raise ValueError("Each numbered suggestion needs one matching status row")
    for number, status, evidence in entries:
        if status not in {"Proposed", "In progress", "Implemented", "Rejected", "Superseded"}:
            raise ValueError(f"Suggestion {number} has an unknown status")
        if status == "Implemented" and not (
                any(link in evidence for link in ("](src/", "](tests/"))
                and any(link in evidence for link in ("](benchmarks/", "](evidence/", "](tools/"))):
            raise ValueError(f"Suggestion {number} requires a code or test link and a benchmark or evidence link")
    count = sum(e[1] == "Implemented" for e in entries)
    if f"**{count} of {len(entries)} implemented**" not in body:
        raise ValueError("Stale suggestion count")


def check_catalogue_pins(workflows, pin=ROOT / "catalogue.json"):
    """Workflows select the catalogue by catalogue.json's tag and digest only.

    No commit pin and no kscript-libraries action. Only the compatibility
    workflow checks out libraries main and shares that checkout across jobs.
    """
    import catalogue
    catalogue.load_pin(pin)
    for path in sorted(workflows.glob("*.yml")):
        text = path.read_text(encoding="utf-8")
        if "kscript-libraries/.github/actions/" in text:
            raise ValueError(f"{path.name} uses a kscript-libraries action")
        refs = re.findall(r"repository: *orimovo/kscript-libraries\s+ref: *([^\n]+)", text)
        allowed = {"main"}
        # A run can share the revision chosen by its own checkout of main.
        # A literal SHA or a caller's expression would pin the libraries.
        build = re.search(r"(?ms)^  library-service:$(.*?)(?=^  [\w-]+:$|\Z)", text)
        if (build and "      commit: ${{ steps.main.outputs.commit }}\n" in build[1]
                and re.search(r"(?m)^      - uses: actions/checkout@\S+\s+id: main\s+with:\s+"
                              r"repository: orimovo/kscript-libraries\s+ref: main$", build[1])):
            allowed.add("${{ needs.library-service.outputs.commit }}")
        if any(ref not in allowed for ref in refs) or (refs and path.name != "compatibility.yml"):
            raise ValueError(f"{path.name} checks out kscript-libraries outside the compatibility job")
    for name in ("ci.yml", "release.yml", "docs.yml"):
        if "tools/catalogue.py" not in (workflows / name).read_text(encoding="utf-8"):
            raise ValueError(f"{name} must fetch the catalogue named by catalogue.json")


def check_feature_tests(workflow):
    """CI runs every test target with the host features, not a list of files.

    A list leaves new feature-gated test files out, and they then never run.
    """
    runs = re.findall(r"cargo nextest run[^\n]*--features [\w,-]*\bhost\b[^\n]*", workflow.read_text(encoding="utf-8"))
    # Nothing may follow: a filter would leave tests out of the one binary.
    if not any(re.search(r"--features \S+ --bins --tests\s*$", run) and "--test" not in run.split() for run in runs):
        raise ValueError(f"{workflow.name} must end a run with the host features and --bins --tests, unfiltered")


def check_workspace_tests(manifest, workflow):
    """A step runs the tests of every other crate of the workspace.

    Cargo runs only the crates in default-members unless a command names one.
    """
    runs = re.findall(r"(?m)cargo nextest run([^\n]*)$", workflow.read_text(encoding="utf-8"))
    for member in re.search(r"(?m)^members = \[(.*)\]$", manifest.read_text(encoding="utf-8"))[1].split(","):
        folder = manifest.parent / member.strip().strip('"')
        if not any("#[test]" in path.read_text(encoding="utf-8") for path in folder.rglob("*.rs")):
            continue
        name = re.search(r'(?m)^name = "(.+)"$', (folder / "Cargo.toml").read_text(encoding="utf-8"))[1]
        # Nothing may follow the name: a filter would leave tests out.
        if not any(run.endswith(f" -p {name}") for run in runs):
            raise ValueError(f"{workflow.name} must end a run with -p {name}, or its tests never run")


def check_shared_tests(workflows):
    """ci.yml and branch.yml run the tests of tests.yml, each of them once.

    A shard left out of a list would drop its tests without a failure.
    """
    for path in sorted(workflows.glob("*.yml")):
        jobs = re.split(r"(?m)^  (?=[\w-]+:$)", path.read_text(encoding="utf-8"))
        calls = [job for job in jobs if "uses: ./.github/workflows/tests.yml" in job]
        if len(calls) != (path.name in ("ci.yml", "branch.yml")):
            raise ValueError(f"{path.name} must {'' if not calls else 'not '}run tests.yml exactly once")
        for job in calls:
            shards = [json.loads(found) for found in re.findall(r"\[[\d, ]*\]", re.search(r"(?m)^ *shards: (.*)$", job)[1])]
            counts = [int(found) for found in re.findall(r"\d+", re.search(r"(?m)^ *of: (.*)$", job)[1])]
            if not shards or shards != [list(range(1, count + 1)) for count in counts]:
                raise ValueError(f"{path.name} must list every shard from 1 to `of`")
            if path.name == "ci.yml" and re.search(r"(?m)^ *(only|if):", job):
                raise ValueError("ci.yml must always run every test")
            # Only a change to documents, as the first job of ci.yml finds it, runs fewer.
            for chosen in re.findall(r"(?m)^ *docs: *(.*?) *$", job):
                if path.name != "ci.yml" or chosen != "${{ needs.platforms.outputs.docs == 'true' }}":
                    raise ValueError(f"{path.name} must not choose the tests of documents alone")


def check_gate_names(workflows):
    """Only ci.yml reports the check that lets a pull request merge.

    GitHub and the queue find a check by its name. A smaller workflow with a job
    of that name could let a commit through that was hardly tested.
    """
    # GitHub also runs .yaml files, which no check here reads.
    for path in sorted(workflows.glob("*.yaml")):
        raise ValueError(f"{path.name} must end in .yml")
    for path in sorted(workflows.glob("*.yml")):
        text = path.read_text(encoding="utf-8")
        # The patterns below find a job only when it is two spaces in, on lines of its own.
        if not re.search(r"(?m)^jobs:[ \t]*(#.*)?\n(\s*(#.*)?\n)*  [^\s#]", text):
            raise ValueError(f"{path.name} must write each job two spaces in, on the lines below `jobs:`")
        # Elsewhere the name may stand in a comment only, however the job is written.
        # The preliminary verdict uses the same pinned branch-name and time
        # checks. The action reference is not a job name.
        if path.name == "quick.yml":
            text = re.sub(r"(?m)^      - uses: orimovo/mergify-config/ci-ok@[0-9a-f]{40} # v1$", "", text)
        if path.name != "ci.yml" and re.search(r"(?i)ci-ok", re.sub(r"(?m)(^|\s)#.*$", "", text)):
            raise ValueError(f"{path.name} must not name a job ['ci-ok']")
        names = (re.findall(r"(?m)^  ['\"]?([\w-]+)['\"]? *:", text)
                 + re.findall(r"(?m)^    ['\"]?name['\"]? *: *(.*?) *$", text))
        # A name that is computed, or written on the lines below it, cannot be read here.
        hidden = lambda name: path.name != "ci.yml" and ("${{" in name or name[:1] in (">", "|", ""))
        gates = [name for name in names if re.search(r"\b(ci-ok|required)\b", name) or hidden(name)]
        if gates != (["ci-ok"] if path.name == "ci.yml" else []):
            raise ValueError(f"{path.name} must not name a job {gates or 'other than ci-ok'}")


def check_test_modules(tests, manifest):
    """The one integration test binary holds every test file.

    Cargo no longer finds them by itself, so a file that tests/main.rs does not
    declare would never run.
    """
    if not re.search(r"(?m)^autotests = false$", manifest.read_text(encoding="utf-8")):
        raise ValueError("Cargo.toml must keep autotests = false")
    main = (tests / "main.rs").read_text(encoding="utf-8")
    if re.search(r"(?m)^\s*#", main):
        raise ValueError("tests/main.rs must not gate a module; put cfg inside the test file")
    declared = set(re.findall(r"(?m)^mod (\w+);$", main))
    found = {path.stem for path in tests.glob("*.rs")} - {"main"}
    found |= {path.parent.name for path in tests.glob("*/mod.rs")}
    if found != declared:
        raise ValueError(f"tests/main.rs must declare every test file: {sorted(found ^ declared)}")


def check_test_filters(workflows, tests):
    """Every module a workflow filters for exists.

    A filter that matches nothing passes as long as another one matches.
    """
    for path in sorted(workflows.glob("*.yml")):
        text = path.read_text(encoding="utf-8")
        names = re.findall(r"(?<=\s)(\w+)::(?=\s|$)", text)
        for group in re.findall(r"test\(/\^\(?([\w|]+)\)?::/\)", text):
            names += group.split("|")
        missing = sorted(name for name in set(names) if not (tests / f"{name}.rs").is_file())
        if missing:
            raise ValueError(f"{path.name} filters for missing test modules: {missing}")


# A string that names a document, or a page of the built-in documentation.
READS_DOCS = re.compile(r'''"(?:\.\./|/)?(?:docs|plans|progress)/[\w./-]*\.\w+"|"guide/|"search_docs"|\["docs", "--(?:print|reference)"''')


def check_document_tests(tests, workflow):
    """A change to documents only runs the tests that read them, so none is left out."""
    text = workflow.read_text(encoding="utf-8")
    found = re.search(r"(?ms)^  documents:\n.*?test\(/\^\(([\w|]+)\)::/\)", text)
    chosen = set(found[1].split("|")) if found else set()
    reading = {path.relative_to(tests).with_suffix("").parts[0]
               for path in tests.rglob("*.rs") if READS_DOCS.search(path.read_text(encoding="utf-8"))}
    if not chosen or reading - chosen:
        raise ValueError(f"{workflow.name} job `documents` must run the tests that read documents: "
                         f"{sorted(reading - chosen)}")


def check_rust_cache(workflows):
    """rust-cache must leave Cargo's bin directory alone.

    Before it saves, it deletes the programs that were in bin when the job
    started, rustc and cargo included. Jobs on one self-hosted machine share
    that directory, so a job that is still building loses its compiler.
    """
    for path in sorted(workflows.glob("*.yml")):
        for step in re.split(r"(?m)^ *- (?=\w+:)", path.read_text(encoding="utf-8")):
            if "uses: Swatinem/rust-cache@" in step and not re.search(r"(?m)^ *cache-bin: *['\"]?false['\"]? *$", step):
                raise ValueError(f"{path.name} must set cache-bin: 'false' on every rust-cache step")


def check_reference(binary):
    directory = ROOT / "tests/reference"
    for name, (code, expected) in CASES.items():
        run = subprocess.run(
            [binary, directory / f"{name}.kscript"], timeout=15,
            capture_output=True, text=True, encoding="utf-8",
        )
        matches = (expected in run.stderr and not run.stdout.strip()
                   if code else run.stdout.strip() == expected and not run.stderr.strip())
        if run.returncode != code or not matches:
            raise ValueError(f"{name}: exit {run.returncode}, stdout {run.stdout!r}, stderr {run.stderr!r}")
        print(f"reference {name} passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, help="Path to the original KScript executable")
    parser.add_argument("--kscript", type=Path, help="New binary for the three-way parity run")
    parser.add_argument("--reference-tree", type=Path, help="Pinned C# source root for --kscript")
    args = parser.parse_args()
    if (args.kscript or args.reference_tree) and not (args.kscript and args.reference_tree and args.reference):
        parser.error("The parity suite needs --reference, --reference-tree and --kscript together")
    parity.cases()
    suite = unittest.defaultTestLoader.discover(str(ROOT / "tools"))
    if not suite.countTestCases() or not unittest.TextTestRunner().run(suite).wasSuccessful():
        return 1
    check_catalogue_pins(ROOT / ".github/workflows")
    check_feature_tests(ROOT / ".github/workflows/tests.yml")
    check_workspace_tests(ROOT / "Cargo.toml", ROOT / ".github/workflows/tests.yml")
    check_shared_tests(ROOT / ".github/workflows")
    check_gate_names(ROOT / ".github/workflows")
    check_rust_cache(ROOT / ".github/workflows")
    check_test_modules(ROOT / "tests", ROOT / "Cargo.toml")
    check_test_filters(ROOT / ".github/workflows", ROOT / "tests")
    check_document_tests(ROOT / "tests", ROOT / ".github/workflows/tests.yml")
    check_suggestions((ROOT / "SUGGESTIONS.md").read_text(encoding="utf-8"))
    index = (ROOT / "README.md").read_text(encoding="utf-8")
    chapters = sorted((ROOT / "docs").rglob("*.md"))
    if not chapters:
        raise ValueError("missing design chapters")
    documents = [ROOT / name for name in (
        "README.md", "AGENTS.md", "PROGRESS.md", "SUGGESTIONS.md", "CONTRIBUTING.md", "SCRATCHPAD.md")]
    documents.extend(sorted((ROOT / "progress").rglob("*.md")))
    documents.extend(sorted((ROOT / "evidence").rglob("*.md")))
    documents.extend(sorted((ROOT / "benchmarks").rglob("*.md")))
    for path in [*documents, *chapters]:
        check_doc(path, ROOT)
        if path in chapters and f"({path.relative_to(ROOT).as_posix()})" not in index:
            raise ValueError(f"{path}: not indexed in README")
    if {p.stem for p in (ROOT / "tests/reference").glob("*.kscript")} != set(CASES):
        raise ValueError("reference fixtures and cases differ")
    print(f"Checked {len(chapters)+len(documents)} documents and {len(CASES)} fixture registrations")
    if args.reference:
        check_reference(args.reference.resolve())
        if args.kscript:
            parity.compare(args.reference_tree.resolve(), args.reference.resolve(), args.kscript.resolve())
    else:
        print("Reference execution skipped. Supply --reference to run it.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        if os.environ.get("GITHUB_ACTIONS"):
            print(f"::error title=Repository check failed::{failed_tests.escape(str(error))}")
        sys.exit(str(error))
