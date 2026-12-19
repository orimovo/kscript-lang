import unittest

import ci_platforms


def files(base=None, head=None):
    contents = {"BASE": base or {}, "HEAD": head or {}}
    return lambda rev, path: contents[rev].get(path)


class PlatformTests(unittest.TestCase):
    def test_plain_changes_run_on_linux_only(self):
        read = files(head={"src/foo.rs": "fn main() {}"})
        for paths in (["docs/ci-cd.md"], ["src/foo.rs"]):
            self.assertEqual(ci_platforms.platforms(paths, read), ci_platforms.LINUX)

    def test_platform_conditional_code_runs_everywhere(self):
        cases = [
            (["src/foo.rs"], files(head={"src/foo.rs": "#[cfg(windows)]\nfn f() {}"})),
            (["src/foo.rs"], files(base={"src/foo.rs": "#[cfg(unix)]\nfn f() {}"}, head={"src/foo.rs": "fn f() {}"})),
            (["tools/x.py"], files(head={"tools/x.py": "import sys\nsys.platform"})),
        ]
        for paths, read in cases:
            self.assertEqual(ci_platforms.platforms(paths, read), ci_platforms.FULL)

    def test_sensitive_paths_run_everywhere(self):
        for path in (".github/workflows/ci.yml", "Cargo.lock", "tests/installer/smoke.py", "src/os/Windows.rs"):
            self.assertEqual(ci_platforms.platforms([path], files()), ci_platforms.FULL)

    def test_unknown_diff_runs_everywhere(self):
        self.assertEqual(ci_platforms.platforms([], files()), ci_platforms.FULL)


if __name__ == "__main__":
    unittest.main()
