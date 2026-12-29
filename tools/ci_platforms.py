#!/usr/bin/env python3
"""Choose the OS runners a pull request needs.

The queue merges a pull request that holds the tip of main without another run,
so that run always gets every platform. One that is behind main cannot merge as
it is: the queue updates it, which starts a new run. Until then a plain source
change runs on Linux only. Paths or code that can behave differently per
platform, and any unknown diff, still select every platform.
Mergify queue PRs (`mergify/*` head branches) and pushes always use the full list.

`--libraries` answers another question: can the tests of kscript-libraries feel
this change? They only run the command that this tree builds.

`--docs` answers whether a change touches documents only.
"""
import argparse
import json
import re
import subprocess

FULL = ["ubuntu-24.04", "windows-2022", "macos-15"]
LINUX = FULL[:1]

PATH_PREFIXES = (".github/", ".cargo/", ".config/", "tests/installer/", "rust-toolchain")
PATH_FILES = {
    "Cargo.toml",
    "Cargo.lock",
    "catalogue.json",
    "tools/debian12.sh",
    "tools/dist.py",
    "tools/preview.py",
    "tools/nextest.py",
    "tools/catalogue.py",
    "tools/macos_cross.py",
    "tools/ci_platforms.py",
}
PATH_BASENAMES = {"build.rs"}
PATH_WORDS = ("windows", "win32", "macos", "darwin")

# File suffix -> regex for platform-conditional code in that kind of file.
RUST = re.compile(r"cfg!?\([^)]*\b(windows|unix|target_os|target_family|target_env)\b")
PYTHON = re.compile(r"\b(sys\.platform|os\.name|platform\.system)\b")
SHELL = re.compile(r"\$RUNNER_OS|runner\.os|\.exe\b")
CONTENT_RULES = {
    ".rs": RUST,
    ".py": PYTHON,
    ".sh": SHELL,
    ".ps1": SHELL,
    ".yml": SHELL,
    ".yaml": SHELL,
}


# Not part of the command, or nothing that a library meets in it.
UNFELT = re.compile(
    r"(docs|progress|evidence|benchmarks|plans|site|tests|tools|\.github|\.config)/"
    r"|(src|meter)/(.*/)?tests(\.rs$|/)|[^/]+\.md$|(un)?install\.(sh|ps1)$")
# These run the library tests, so a change to them tries itself.
LIBRARY_RUN = {".github/workflows/ci.yml", ".github/workflows/ci-package-x64.yml", ".github/workflows/compatibility.yml",
               ".github/workflows/library-service.yml", "tools/ecosystem.py"}


# A change to these alone needs the documentation checks and the tests that read
# them: no package, budget or other platform. The installer jobs run the commands
# of the first application guide, so a change to it needs them.
DOCS = re.compile(r"(docs|plans|progress)/")
INSTALLED = {"docs/guide.md"}


def docs_only(paths):
    """Whether a change touches documents only. An empty diff cannot tell."""
    return bool(paths) and all(DOCS.match(path) and path not in INSTALLED for path in paths)


def felt(paths):
    """Whether the library tests can come out differently. An empty diff cannot tell."""
    return not paths or any(path in LIBRARY_RUN or not UNFELT.match(path) for path in paths)


def sensitive_path(path):
    lower = path.lower()
    return (
        path.startswith(PATH_PREFIXES)
        or path in PATH_FILES
        or path.rsplit("/", 1)[-1] in PATH_BASENAMES
        or any(word in lower for word in PATH_WORDS)
    )


def sensitive_content(path, text):
    for suffix, pattern in CONTENT_RULES.items():
        if path.endswith(suffix):
            return bool(text and pattern.search(text))
    return False


def platforms(paths, read, base="BASE", head="HEAD"):
    """Return the runner list; read(rev, path) gives file text or None."""
    if not paths:
        return list(FULL)
    for path in paths:
        if sensitive_path(path):
            return list(FULL)
        if any(sensitive_content(path, read(rev, path)) for rev in (base, head)):
            return list(FULL)
    return list(LINUX)


def holds_base(merge, branch, cwd=None):
    """Merging changed nothing, so the branch already holds the tip of its target.

    A branch that is behind can only pass for one that is not, by holding the
    same files. It then gets every platform, never fewer.
    """
    trees = [git("rev-parse", "--verify", f"{rev}^{{tree}}", cwd=cwd) for rev in (merge, branch)]
    return trees[0] == trees[1]


def git(*args, cwd=None):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True, cwd=cwd).stdout


def read_git(rev, path):
    try:
        return git("show", f"{rev}:{path}")
    except subprocess.CalledProcessError:
        return None


def changed(base, head):
    return [path for path in git("diff", "--name-only", "--no-renames", base, head).split("\n") if path]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base")
    parser.add_argument("--head")
    parser.add_argument("--branch", help="The pull request's own commit. --head is its merge into --base")
    parser.add_argument("--archive-match", action="store_true",
                        help="Can this merge reuse the PR test archive? Scheduling hint only")
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--libraries", action="store_true", help="Print whether the library tests are needed, true or false")
    parser.add_argument("--docs", action="store_true", help="Print whether the change is documents only, true or false")
    args = parser.parse_args()
    if args.archive_match:
        # Match the archive producer's non-input roots. Scurry still verifies
        # the complete producer, artifact and platform before anything can run.
        try:
            ignored = ("progress", "site", "PROGRESS.md", "SCRATCHPAD.md", "SUGGESTIONS.md")
            git("diff", "--quiet", args.branch, args.head, "--", ".", *(f":(exclude){name}" for name in ignored))
            result = True
        except (subprocess.CalledProcessError, OSError, TypeError):
            result = False
    elif args.libraries or args.docs:
        try:
            result = (felt if args.libraries else docs_only)(changed(args.base, args.head))
        except (subprocess.CalledProcessError, OSError, TypeError):
            # A diff that nobody can read is run in full.
            result = args.libraries
    elif args.full or not (args.base and args.head and args.branch):
        result = list(FULL)
    else:
        try:
            if holds_base(args.head, args.branch):
                result = list(FULL)
            else:
                result = platforms(changed(args.base, args.head), read_git, args.base, args.head)
        except (subprocess.CalledProcessError, OSError):
            result = list(FULL)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
