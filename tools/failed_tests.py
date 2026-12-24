#!/usr/bin/env python3
"""Name the tests a failed nextest run reported, for the run's front page.

    python3 -B tools/failed_tests.py target/nextest/default/junit.xml

nextest replaces the report on every run and a CI job stops at the first step
that fails, so the report is the one of the failed step or of the step before.
"""
import os
import sys
import xml.etree.ElementTree as ElementTree

# GitHub shows ten annotations per step. The summary lists every test.
ANNOTATIONS = 10


def failures(report):
    """The names of the failed tests, in order. None when there is no report."""
    try:
        root = ElementTree.parse(report).getroot()
    except (OSError, ElementTree.ParseError):
        return None
    return sorted({case.get("name", "?") for case in root.iter("testcase")
                   if case.find("failure") is not None or case.find("error") is not None})


def escape(text):
    """A test name is data: it must not end the workflow command it is printed in."""
    return text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def report(names):
    if not names:
        return ["::error title=No test failed::A step before or beside the tests did. Open the job for its output."], []
    lines = [f"::error title=Test failed::{escape(name)}" for name in names[:ANNOTATIONS]]
    if len(names) > ANNOTATIONS:
        lines.append(f"{len(names)} tests failed. The summary lists them all.")
    code = [name.replace("`", "'").replace("\n", " ") for name in names]
    return lines, ["### Failed tests", "", *(f"- `{name}`" for name in code), ""]


def main(path):
    lines, summary = report(failures(path))
    print("\n".join(lines))
    if summary and (target := os.environ.get("GITHUB_STEP_SUMMARY")):
        with open(target, "a", encoding="utf-8") as handle:
            handle.write("\n".join(summary))


if __name__ == "__main__":
    main(sys.argv[1])
