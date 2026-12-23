"""The /v/ folder: only verified release files, and the index both FlowIDE generations read."""
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZipFile

import site_versions as site


def extension(**extra):
    data = BytesIO()
    with ZipFile(data, "w") as archive:
        for name in ("extension/package.json", "extension/syntaxes/kscript.tmLanguage.json", "extension/language-configuration.json",
                     "extension/kscript.schema.json", "extension/extension.js", "extension/../../escape.json", *extra):
            archive.writestr(name, "{}")
    return data.getvalue()


def sums(vsix, names=site.PROGRAMS):
    return "".join(f"{digest}  {name}\n" for digest, name in
                   [("a" * 64, name) for name in names] + [(sha256(vsix).hexdigest(), site.EXTENSION)]).encode()


class Versions(unittest.TestCase):
    def folder(self, *versions, vsix=None, listing=None):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        vsix = vsix or extension()
        for version in versions:
            path = Path(temp.name) / version
            path.mkdir()
            (path / site.EXTENSION).write_bytes(vsix)
            (path / site.SUMS).write_bytes(listing if listing is not None else sums(vsix))
        return Path(temp.name)

    def test_each_version_and_latest_have_the_files_an_editor_reads(self):
        files = site.pages(self.folder("0.9.0", "0.14.0"))
        for version in ("0.9.0", "0.14.0", "latest"):
            names = {url.removeprefix(f"/v/{version}/") for url in files if url.startswith(f"/v/{version}/")}
            self.assertEqual(names, {site.SUMS, site.EXTENSION, site.OLD_EXTENSION, "languages/package.json", "languages/kscript.schema.json",
                                     "languages/language-configuration.json", "languages/syntaxes/kscript.tmLanguage.json"})

    def test_latest_is_the_newest_native_version(self):
        index = json.loads(site.pages(self.folder("0.9.0", "0.14.0"))["/v/index.json"])
        self.assertEqual(index["latest"], "0.14.0")
        # The rule of a FlowIDE that knows native, then of one that does not.
        self.assertEqual([v for v in index["versions"] if site.order(v) <= site.order(index["latest"])], ["0.9.0", "0.14.0"])
        self.assertEqual(max(index["versions"], key=site.order), "0.71.0")

    def test_no_native_release_writes_nothing(self):
        # The server's own index then stays in use.
        self.assertEqual(site.pages(self.folder()), {})

    def test_unverified_files_are_refused(self):
        vsix = extension()
        for listing in (sums(b"other"), sums(vsix, site.PROGRAMS[1:]), sums(vsix) + sums(vsix), b"", b"nonsense\n"):
            with self.subTest(listing=listing[:20]), self.assertRaises(ValueError):
                site.pages(self.folder("0.14.0", vsix=vsix, listing=listing))
        with self.assertRaises(ValueError):
            site.pages(self.folder("0.14.0", vsix=b"not a zip"))

    def test_native_versions_never_mix_with_the_csharp_ones(self):
        with self.assertRaises(ValueError):
            site.pages(self.folder("0.65.3"))

    def test_only_releases_with_the_extension_are_listed(self):
        folder = self.folder()
        (folder / "releases.txt").write_text("0.14.0|2026-12-24|December 24, 2026|1\n0.13.0|2026-12-22|December 22, 2026|1\n")
        (folder / "files-0.14.0.txt").write_text(f"{site.EXTENSION}|{site.EXTENSION}|42 KB\n")
        (folder / "files-0.13.0.txt").write_text("Checksums|SHA256SUMS|2 KB\n")
        self.assertEqual(site.listed(folder), ["0.14.0"])


if __name__ == "__main__":
    unittest.main()
