"""Every code sample on the home page must compile with the current compiler.

The samples are the highlighted fragments in site/_components. This strips the
highlighting, writes each one to a file and runs `kscript check` on it. Set
KSCRIPT to the compiler to use, as ci.yml does: then nothing is skipped. Or build
target/debug/kscript first. Without a compiler these tests skip. The libraries
that samples import come from the catalogue that KSCRIPT_CATALOG names, or from a
kscript-libraries checkout. The desktop library also needs a compiler built with
`--features host`. A KS_RENAMED failure usually means that the checkout is old.
"""
import html
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
COMPONENTS = ROOT / "site/_components"
SOURCE = re.compile(r"let source = ```html\n(.*?)\n```\n\s*return window\.render\(\"([^\"]+)\", source", re.S)
FRAGMENT = re.compile(r"<pre><code>(.*?)</code></pre>", re.S)
# What a compiler built without `--features host` says about a service library.
NO_HOST = "Unknown function hostService"
PACKAGES = ("kscript-html", "kscript-desktop", "kscript-service")
IMPORTS = {"html.": 'import "kscript/html" as html\n', "desktop.": 'import "kscript/desktop" as desktop\n'}


def plain(markup):
    return html.unescape(re.sub(r"<[^>]+>", "", markup)).strip() + "\n"


def samples():
    found = {}
    for path in sorted(COMPONENTS.glob("*.kscript")):
        text = path.read_text(encoding="utf-8")
        for markup, name in SOURCE.findall(text):
            found[f"{path.stem}/{name}"] = plain(markup)
        if path.stem == "surfaces":
            for index, markup in enumerate(FRAGMENT.findall(text)):
                code = plain(markup)
                header = "".join(line for prefix, line in IMPORTS.items() if prefix in code and line not in code)
                found[f"surfaces/{index}"] = header + code
    return found


def compiler():
    if named := os.environ.get("KSCRIPT"):
        return Path(named).resolve(strict=True)
    for candidate in (ROOT / "target/debug/kscript", ROOT / "target/release/kscript"):
        if candidate.is_file():
            return candidate
    return None


def libraries():
    """The text of each library file the samples import, by path, or None when there is no copy at hand."""
    named, catalogue = os.environ.get("KSCRIPT_LIBRARIES"), os.environ.get("KSCRIPT_CATALOG")
    if catalogue and not named:
        files = json.loads(Path(catalogue).read_text(encoding="utf-8"))["files"]
        return {path: text for path, text in files.items() if path.startswith(tuple(name + "/" for name in PACKAGES))}
    for folder in ([Path(named)] if named else [parent / "kscript-libraries/libraries" for parent in ROOT.parents]):
        if all((folder / name / "src/index.kscript").is_file() for name in PACKAGES):
            return {path.relative_to(folder).as_posix(): path.read_text(encoding="utf-8") for name in PACKAGES
                    for path in (folder / name).rglob("*") if path.suffix in (".kscript", ".json") and "tests" not in path.parts}
    return None


def project(folder, files):
    """A project that declares the libraries the samples import."""
    for path, text in files.items():
        (folder / path).parent.mkdir(parents=True, exist_ok=True)
        (folder / path).write_text(text, encoding="utf-8")
    (folder / "kscript.json").write_text(json.dumps({"schemaVersion": 1, "dependencies": {
        "kscript/html": {"path": "kscript-html"}, "kscript/desktop": {"path": "kscript-desktop", "service": True}, "kscript/service": {"path": "kscript-service"}}}), encoding="utf-8")


class HomeSamples(unittest.TestCase):
    def test_samples_are_found(self):
        self.assertGreaterEqual(len(samples()), 8)

    def test_every_sample_compiles(self):
        cli = compiler()
        if cli is None:
            self.skipTest("no compiler built")
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            found = libraries()
            if found is not None:
                project(folder, found)
            for name, code in samples().items():
                if found is None and "import " in code:
                    continue
                with self.subTest(sample=name):
                    # The shown file name decides how the compiler treats it, as in `x.test.kscript`.
                    source = folder / (re.sub(r"[^\w.]", "_", name.split("/", 1)[1]).replace("_kscript", ".kscript")
                                       if name.startswith(("features", "showcase", "home")) else re.sub(r"\W", "_", name) + ".kscript")
                    source.write_text(code, encoding="utf-8")
                    run = subprocess.run([str(cli), "check", str(source), "--json"], cwd=folder, capture_output=True, timeout=60)
                    reply = json.loads(run.stdout)
                    if "KSCRIPT" not in os.environ and any(d.get("message") == NO_HOST for d in reply.get("diagnostics", [])):
                        self.skipTest("compiler built without --features host")
                    self.assertEqual(run.returncode, 0, [d.get("code") for d in reply.get("diagnostics", [])])

    def test_the_hero_sample_prints_the_output_shown_beside_it(self):
        cli = compiler()
        if cli is None:
            self.skipTest("no compiler built")
        code = samples()["home/hello.kscript"]
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "hello.kscript"
            source.write_text(code, encoding="utf-8")
            run = subprocess.run([str(cli), "run", str(source)], capture_output=True, timeout=60, text=True)
        shown = re.search(r'window\.render\("hello\.kscript", source->trim\(\), "([^"]+)"\)',
                          (COMPONENTS / "home.kscript").read_text(encoding="utf-8")).group(1)
        self.assertEqual(json.loads(run.stdout)["result"]["output"].strip(), shown)


if __name__ == "__main__":
    unittest.main()
