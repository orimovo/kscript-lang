import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest

import cut_release


TAG, SHA = "catalog/1.1", "a" * 64


OLD_UPDATER = r"""/^ *version=/ {v=$2; n++; fields=NF} END {
    if(n!=1 || fields!=2 || v!~/^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$/) exit 1
    split(old,a,/[.-]/)
    split(v,b,/[.-]/)
    if(!a[4]) a[4]="stable"
    if(!b[4]) b[4]="stable"
    for(i=1; i<=5; i++) if(a[i]!=b[i]) break
    if (a[i] < b[i]) print v
    else print old
}"""


def fixture(version, final=None, candidates=None):
    """The pins of a release. A candidate leaves the final release as it was."""
    if "-" in version:
        final, candidates = final or "1.9.8", candidates or [version]
    else:
        final, candidates = version, []
    lines = "".join(f"    candidate={item}\n" for item in candidates)
    cli = f'name = "kscript"\nversion = "{version}"\n'
    image = f'name = "kscript-image"\nversion = "{version}"\n'
    dependency = 'name = "other"\nversion = "1.9.8"\n'
    return {
        "Cargo.toml": f'[package]\n{cli}\n[dependencies.other]\nversion = "1.9.8"\n',
        "image/Cargo.toml": f"[package]\n{image}",
        "Cargo.lock": f"version = 4\n[[package]]\n{cli}[[package]]\n{dependency}[[package]]\n{image}",
        "install.sh": (f"    version={final}\n{cut_release.MARK}\n{lines}"
                       f"# 1.9.8\n    pinned_tag={TAG}\n    pinned_sha256={SHA}\n"
                       f"    candidate_tag={TAG}\n    candidate_sha256={SHA}\n"),
        "install.ps1": (f"$version = '{final}'\r\n$candidate = '{''.join(candidates[-1:])}'\r\n"
                        f"$pinnedTag = '{TAG}'\r\n$pinnedSha256 = '{SHA}'\r\n"
                        f"$candidateTag = '{TAG}'\r\n$candidateSha256 = '{SHA}'\r\n"),
    }


class CutReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        (self.root / "image").mkdir()
        (self.root / "tools").mkdir()
        self.script = shutil.copy2(cut_release.__file__, self.root / "tools")
        self.populate(fixture("1.9.8"))
        self.pin(TAG, SHA)

    def pin(self, tag, digest):
        (self.root / "catalogue.json").write_text(f'{{"tag": "{tag}", "sha256": "{digest}"}}')

    def catalogue_pins(self):
        files = self.snapshot()
        found = {}
        for kind in ("pinned", "candidate"):
            shell = re.search(rf"{kind}_tag=(\S+)\n +{kind}_sha256=(\S+)", files["install.sh"])
            windows = re.search(rf"\${kind}Tag = '([^']*)'\s+\${kind}Sha256 = '([^']*)'",
                                files["install.ps1"])
            self.assertEqual(shell.groups(), windows.groups())
            found[kind] = shell.groups()
        return found["pinned"], found["candidate"]

    def test_installers_follow_the_catalogue_pin(self):
        final, newest = ("catalog/2.1", "b" * 64), ("catalog/3.1", "c" * 64)
        self.pin(*final)
        self.cli("--version=patch", "--write")
        self.assertEqual(self.catalogue_pins(), (final, (TAG, SHA)))
        # A candidate leaves the catalogue of the final release as it was.
        self.pin(*newest)
        self.cli("--version=1.10.0-rc.1", "--write")
        self.assertEqual(self.catalogue_pins(), (final, newest))

    def test_cuts_the_installers_of_this_repository(self):
        repository = Path(cut_release.__file__).resolve().parents[1]
        files = {name: (repository / name).read_bytes().decode() for name in fixture("")}
        current = tomllib.loads(files["Cargo.toml"])["package"]["version"]
        core = current.split("-")[0].split(".")
        following = f"{core[0]}.{core[1]}.{int(core[2]) + 1}"
        for target, kind in ((following, "pinned"), (f"{following}-rc.1", "candidate")):
            with self.subTest(target=target):
                self.populate(files)
                before = self.catalogue_pins()
                self.pin("catalog/9999.1", "e" * 64)
                self.cli(f"--version={target}", "--write")
                pinned, candidate = self.catalogue_pins()
                changed = ("catalog/9999.1", "e" * 64)
                self.assertEqual(pinned, changed if kind == "pinned" else before[0])
                self.assertEqual(candidate, changed if kind == "candidate" else before[1])
                self.cli("--current")

    def populate(self, files):
        for path, text in files.items():
            (self.root / path).write_bytes(text.encode())

    def snapshot(self):
        return {path: (self.root / path).read_bytes().decode() for path in fixture("")}

    def cli(self, *args, reject=False):
        before = self.snapshot()
        run = subprocess.run([sys.executable, "-B", self.script, *args], cwd=self.root,
                             text=True, capture_output=True, timeout=10)
        if reject or "--write" not in args:
            self.assertEqual(before, self.snapshot())
        if reject:
            self.assertEqual(run.returncode, 2, run.stderr)
            self.assertEqual(run.stdout, "")
        else:
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertEqual(run.stderr, "")
        return run.stdout

    def test_dry_run_and_exact_version_edits(self):
        self.assertEqual(self.cli("--current"), "1.9.8\n")
        for request, target in (("patch", "1.9.9"), ("minor", "1.10.0"), ("major", "2.0.0")):
            self.assertEqual(self.cli(f"--version={request}"), target + "\n")
        for request, target in (("1.9.9-rc.2", "1.9.9-rc.2"), ("patch", "1.9.9")):
            self.assertEqual(self.cli(f"--version={request}", "--write"), target + "\n")
            self.assertEqual(self.snapshot(), fixture(target))
            self.assertEqual(self.cli("--current"), target + "\n")

    def test_a_candidate_never_takes_the_line_that_older_updaters_read(self):
        steps = (("1.9.9-rc.1", "1.9.8", ["1.9.9-rc.1"]),
                 ("1.9.9-rc.2", "1.9.8", ["1.9.9-rc.2"]),
                 # A second number keeps the first one's newest candidate.
                 ("1.10.0-rc.1", "1.9.8", ["1.9.9-rc.2", "1.10.0-rc.1"]),
                 ("1.10.0-rc.2", "1.9.8", ["1.9.9-rc.2", "1.10.0-rc.2"]),
                 # A final release ends its own candidates and the older ones.
                 ("1.10.0", "1.10.0", []),
                 ("1.10.1-rc.1", "1.10.0", ["1.10.1-rc.1"]))
        for target, final, candidates in steps:
            with self.subTest(target=target):
                self.cli(f"--version={target}", "--write")
                self.assertEqual(self.snapshot(), fixture(target, final, candidates))
                self.cli("--current")

    def test_the_updater_of_0_17_1_never_sees_a_candidate(self):
        for target, expected in (("1.9.9-rc.1", "1.9.8"), ("1.9.9", "1.9.9"), ("1.10.0-rc.1", "1.9.9")):
            self.cli(f"--version={target}", "--write")
            # The awk program of src/update.sh in 0.17.1, updating from 1.0.0.
            found = subprocess.run(["awk", "-F=", "-v", "old=1.0.0", OLD_UPDATER, "install.sh"],
                                   cwd=self.root, check=True, capture_output=True, text=True).stdout
            self.assertEqual(found, expected + "\n", target)

    def test_refuses_candidate_lines_it_did_not_write(self):
        good = fixture("1.9.9-rc.2")
        shell = good["install.sh"]
        line = "    candidate=1.9.9-rc.2\n"
        for broken in (shell.replace(line, ""), shell.replace(line, line + line),
                       shell.replace(line, "    candidate=1.9.9-rc.1\n" + line),
                       shell.replace(line, "    candidate=1.9.9\n"),
                       shell.replace(line, "    candidate=1.10.0-rc.1\n" + line),
                       shell + "    candidate=2.0.0-rc.1\n",
                       shell.replace("version=1.9.8", "version=1.9.9-rc.2")):
            with self.subTest(broken=broken):
                self.populate({**good, "install.sh": broken})
                self.cli("--current", reject=True)
                self.cli("--version=patch", "--write", reject=True)
        ps1 = good["install.ps1"].replace("$candidate = '1.9.9-rc.2'", "$candidate = ''")
        self.populate({**good, "install.ps1": ps1})
        self.cli("--version=patch", "--write", reject=True)

    def test_strict_order(self):
        versions = ["1.9.8", "1.9.9-alpha.0", "1.9.9-beta.11", "1.9.9-rc.2", "1.9.9-rc.10", "1.9.9"]
        for old, new in zip(versions, versions[1:]):
            self.assertEqual(cut_release.next_version(old, new), new)
            with self.assertRaises(ValueError):
                cut_release.next_version(new, old)
        for invalid in ("1.9.8", "2.0", "2.0.0+meta", "v2.0.0", "02.0.0", "2.0.0-rc.01", "2.0.0-rc",
                        "2.0.0-dev.1", "2.0.0-β.2", "2.0.0\n", "2147483648.0.0", "2.0.0-alpha.9007199254740992"):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                cut_release.next_version("1.9.8", invalid)

    def test_rejected_arguments(self):
        for args in (("--current",), ("--version=patch", "--version=major"),
                     ("--version=1.9.8",), ("--version=2.0.0\nx=true",), ("--version=../Cargo.toml",),
                     ("--version=patch", "--root=."), ("--version=patch", "--write")):
            with self.subTest(args=args):
                self.cli(*args, "--write", reject=True)

    def test_stale_or_duplicate_pins_fail_before_writes(self):
        originals = fixture("1.9.8")
        for path, text in originals.items():
            for broken in (text.replace("1.9.8", "1.9.7", 1), text + text):
                with self.subTest(path=path):
                    self.populate({**originals, path: broken})
                    self.cli("--version=patch", "--write", reject=True)
        for shell in ("\tversion=1.9.8\n", originals["install.sh"] + "\tversion=1.9.7\n"):
            self.populate({**originals, "install.sh": shell})
            self.cli("--version=patch", "--write", reject=True)
        lock = originals["Cargo.lock"]
        for broken in (lock.replace("kscript-image", "other-image"),
                       lock.replace('name = "kscript-image"', 'name = "kscript-image"\nsource = "external"'),
                       lock + '[[package]]\nname = "kscript"\nversion = "1.9.8"\n',
                       lock.replace('name = "kscript-image"\nversion = "1.9.8"',
                                    'name = "kscript-image"\nversion = "1.9.7"')):
            self.populate({**originals, "Cargo.lock": broken})
            self.cli("--current", reject=True)
            self.cli("--version=patch", "--write", reject=True)

    @unittest.skipIf(os.name == "nt", "Windows symlinks may require special privileges")
    def test_refuses_linked_targets(self):
        shell = self.root / "install.sh"
        original = shell.rename(self.root / "copy.sh")
        shell.symlink_to(original)
        self.cli("--version=patch", "--write", reject=True)
        shell.unlink()
        shell.hardlink_to(original)
        self.cli("--version=patch", "--write", reject=True)


if __name__ == "__main__":
    unittest.main()
