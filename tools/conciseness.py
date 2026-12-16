"""Audit the size of matched KScript applications without running their code."""
import argparse
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
from typing import NamedTuple

import compatibility
import parity

ROOT = Path(__file__).resolve().parents[1]
FRAMEWORK = {
    "ping": ("docs/http.md", "GET /ping returns pong. HEAD omits the body. POST returns 405. "
             "Missing routes return 404.",
             "Let the routes package own method selection and error replies for a single text route."),
    "health": ("samples/http-app/api.kscript", "GET and HEAD /api/health return JSON metadata, DENY and "
               "nosniff. POST returns 405. Missing routes return 404. Only the health route and header policy are extracted.",
               "Move dispatch and response forwarding into reusable web APIs. Preserve HEAD and both headers."),
    "markdown": ("samples/scripts/tests/language/safe-markdown.test.kscript",
                 "Escape raw script markup and render a bold label and HTTPS link.",
                 "Keep the escaping and formatting examples together when changing rendering APIs."),
}
# The helper files below are part of the C# application, unlike the installed HTTP framework.
HEALTH_HELPERS = ("samples/http-app/controllers/people.kscript", "samples/http-app/middleware/security.kscript")

TOKEN = re.compile(r"(?P<block>```.*?```)|(?P<comment>//[^\n]*|/\*.*?\*/)"
                   r"|(?P<invalid>```|/\*)|\s+|.", re.S)


def tokens(text):
    # A double-quoted string can contain expressions that contain strings.
    # Single-quoted strings and fenced bodies are data throughout.
    stack = []
    pos = 0
    while pos < len(text):
        c = text[pos]
        if stack and stack[-1] in ("'", '"'):
            if c == "\n":
                raise ValueError("unclosed string")
            if c == stack[-1]:
                stack.pop()
            elif c == "{" and stack[-1] == '"':
                stack.append("}")
            end = pos + (2 if c == "\\" else 1)
            yield text[pos:end], True
            pos = end
            continue
        match = TOKEN.match(text, pos)
        pos = match.end()
        if match.lastgroup == "invalid":
            raise ValueError("unclosed comment or text block")
        if c in ("'", '"'):
            stack.append(c)
        elif stack and c == "{":
            stack.append("}")
        elif stack and c == "}":
            stack.pop()
        yield match[0], match.lastgroup != "comment" and not c.isspace()
    if stack:
        raise ValueError("unclosed string or interpolation")


def measure(text):
    """Return normalized Unicode characters and nonblank, non-comment source lines."""
    text = text.removeprefix("\ufeff").replace("\r\n", "\n").replace("\r", "\n")
    chars = lines = 0
    code = False
    for value, counted in tokens(text):
        if not counted:
            if "\n" in value:
                lines += code
                code = False
            continue
        chars += len(value)
        if "\n" in value:
            lines += sum(bool(part.strip()) for part in value.split("\n")[:-1])
        code = True
    return chars, lines + code


def over_limit(reference, native):
    if min(reference, native) <= 0:
        raise ValueError("expected nonempty programs on both sides")
    return native * 10 > reference * 11


@dataclass
class Program:
    files: dict[str, str]
    chars: int
    lines: int


def program(root, paths, packages=()):
    """Count each local application file once. Reject absent or unreviewed imports."""
    files = {}
    chars = lines = 0
    for path in sorted(set(paths)):
        if path.resolve() != path or not path.is_relative_to(root) or not path.is_file():
            raise ValueError(f"Expected ordinary source file in project: {path}")
        name = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8")
        size, count = measure(text)
        files[name] = text
        chars += size
        lines += count
    if not chars:
        raise ValueError(f"Missing or empty program: {list(files)}")
    for name, text in files.items():
        for target in re.findall(r"""(?m)^\s*import\s+["']([^"']+)["']""", text):
            local = ((root / name).parent / target).resolve()
            if target not in packages and (not local.is_relative_to(root) or
                                           local.relative_to(root).as_posix() not in files):
                raise ValueError(f"{name}: uncounted import {target}")
    return Program(files, chars, lines)


@dataclass
class Pair:
    name: str
    original: Program
    native: Program
    source: str
    contract: str
    remedy: str = "Review repeated declarations and calls. Retain all inputs and checks."

    @property
    def failed(self):
        return over_limit(self.original.chars, self.native.chars)


def scripts(folder):
    for file in sorted(folder.rglob("*")):
        if file.is_symlink():
            raise ValueError(f"Unexpected symbolic link: {file}")
        if file.suffix == ".kscript" and file.is_file():
            yield file


def examples(root):
    base = root / "examples"
    cases = base / "compatibility"
    for name, row in sorted(parity.cases(cases).items()):
        def side(folder):
            return program(root, [folder / f"{name}.kscript", *scripts(folder / name)])
        yield Pair(name, side(cases / "original"), side(cases), row["source"],
                   f"Exact output of the adapted example ({len(row['stdout'].splitlines())} lines).")

    yield Pair("email", program(root, [root / "tests/reference/email.kscript"]),
               program(root, [base / "email.kscript"]), "tests/reference/email.kscript",
               "Trim the address and print the lowercase domain example.com.")
    math = base / "mathlib"
    local = [file for file in scripts(math) if file.relative_to(math).parts[0] not in ("reference", "packages")]
    yield Pair("integer-math", program(root, scripts(math / "reference"), {"integer-math/index.kscript"}),
               program(root, local, {"orimovo/integer-math"}), "libraries/integer-math/index.kscript",
               "13 calls including 170! as decimal output. The caller imports a reusable library.")
    for name, (source, contract, remedy) in FRAMEWORK.items():
        folder = cases / "framework" / name
        entry = {"health": "api.kscript", "ping": "routes.kscript"}.get(name, "main.kscript")
        for path in (folder / "original" / entry, folder / "native/main.kscript"):
            if not path.is_file():
                raise ValueError(f"Missing comparison entry: {path}")
        yield Pair(name, program(root, scripts(folder / "original")),
                   program(root, scripts(folder / "native"),
                           {"kscript/web", "kscript/router", "kscript/routes", "kscript/http", "kscript/markdown"}),
                   source, contract, remedy)


class Audit(NamedTuple):
    pairs: list[Pair]
    remaining: list[str]
    total: int
    covered: int
    missing: list[str] | None
    math: Program
    original_math: Program | None
    library_examples: dict[str, tuple[int, int]] | None


def inventory(root, reference, libraries=None):
    files = {file.relative_to(root).as_posix() for file in scripts(root / "examples")}
    pairs = list(examples(root))
    if len({p.name for p in pairs}) != len(pairs):
        raise ValueError("Duplicate comparison name")
    used = {name for pair in pairs for side in (pair.original, pair.native) for name in side.files}
    math = program(root, scripts(root / "examples/mathlib/packages"))
    remaining = sorted(files - used - math.files.keys())
    extra = [name for name in remaining if name.startswith("examples/compatibility/")]
    if extra:
        raise ValueError(f"Unregistered comparison files: {extra}")
    baseline = json.loads((compatibility.BASELINE / "inventory.json").read_text(encoding="utf-8"))
    samples = {p.source for p in pairs if p.source.startswith("samples/")} | set(HEALTH_HELPERS)
    total = baseline["groups"]["sample scripts"]["files"]
    missing = original_math = None
    if reference:
        actual, paths = compatibility.scan(reference)
        compatibility.verify(actual, baseline)
        if not samples.issubset(paths["sample scripts"]):
            raise ValueError("Comparison refers to an unknown sample")
        missing = sorted(set(paths["sample scripts"]) - samples)
        original_math = program(reference, [reference / "libraries/integer-math/index.kscript"])
        original = root / "examples/compatibility/framework"
        for path in HEALTH_HELPERS:
            extract = original / "health/original" / Path(path).relative_to("samples/http-app")
            if extract.read_text(encoding="utf-8") not in (reference / path).read_text(encoding="utf-8"):
                raise ValueError(f"Changed health helper extract: {path}")
        ping = (original / "ping/original/routes.kscript").read_text(encoding="utf-8")
        if ping.partition("\n")[2] not in (reference / "docs/http.md").read_text(encoding="utf-8"):
            raise ValueError("Changed ping reference from docs/http.md")
    external = None
    if libraries:
        external = {p.relative_to(libraries).as_posix(): measure(p.read_text(encoding="utf-8"))
                    for p in scripts(libraries / "examples")}
        if not external:
            raise ValueError("No example scripts found in the supplied library checkout")
    return Audit(pairs, remaining, total, len(samples), missing, math, original_math, external)


def summary(pairs):
    failures = [pair.name for pair in pairs if pair.failed]
    return (f"{len(pairs) - len(failures)}/{len(pairs)} application pairs within 110%. "
            f"{len(failures)} over budget" + (f" — {', '.join(failures)}." if failures else "."))


def report(pairs, remaining, total, covered, missing, math, original_math, library_examples):
    yield "# KScript source length audit\n"
    yield summary(pairs) + "\n"
    snapshot = {name: text for pair in pairs for side in (pair.original, pair.native)
                for name, text in side.files.items()}
    digest = hashlib.sha256(json.dumps(snapshot, sort_keys=True).encode()).hexdigest()
    yield f"Measured application source snapshot (SHA-256) `{digest}`.\n"
    yield (f"C# means KScript for the original runtime at `{compatibility.REVISION}`. "
           "The comparisons use selected extracts, including their imports and local helpers. "
           "The count excludes comments and whitespace outside literal text. An exact 110% passes. "
           "Source lines excluding blank and comment lines are context only. This scan executes no code.\n")
    yield "| Example | C# chars | Native chars | Native / C# | Lines C# → native | Result |"
    yield "| --- | ---: | ---: | ---: | ---: | --- |"
    for pair in pairs:
        old, new = pair.original, pair.native
        result = "OVER" if pair.failed else "pass"
        yield (f"| {pair.name} | {old.chars} | {new.chars} | {new.chars / old.chars:.1%} "
               f"| {old.lines} → {new.lines} | {result} |")
    yield "\n## Gaps and remediation\n"
    for pair in pairs:
        if pair.failed:
            excess = pair.native.chars - pair.original.chars * 11 // 10
            yield f"- **{pair.name}** exceeds its allowance by {excess} characters. {pair.remedy}"
    if not any(pair.failed for pair in pairs):
        yield "No application pair exceeds the allowance."
    yield ("\nThe first native ping handler used 353 characters against 55 on C#. "
           "The routes package now handles dispatch, error responses and HEAD. "
           "Before adding full applications, compare authentication, persistence, rejected "
           "requests and rendered responses under the same fixtures.")
    yield "\n## Package cost\n"
    yield ("Reusable libraries are separate from the application budget. Both integer-math callers "
           "include the import. The native implementation works around the signed 64-bit limit by "
           "multiplying decimal digits above 20!. The original supports large integer products.\n")
    yield f"- Native integer-math package uses {math.chars} characters on {math.lines} lines."
    if original_math:
        yield f"- Original integer-math package uses {original_math.chars} characters on {original_math.lines} lines."
        yield f"- The implementation alone is {math.chars / original_math.chars:.1%} of the original."
    else:
        yield "- Supply `--reference-tree` to measure the original package."
    yield "\n## Coverage limits\n"
    yield (f"{covered} of {total} pinned sample scripts supply extracts. {total - covered} supply none. "
           "Extracts do not establish whole-application equivalence. No framework implementation, "
           "dependency manifest, generated lock, benchmark outside examples or external app is scored.\n")
    yield f"### Native example files without a paired case ({len(remaining)})\n"
    for name in remaining:
        yield f"- `{name}`"
    if library_examples:
        yield f"\n### Unpaired kscript-libraries example files ({len(library_examples)})\n"
        yield "| File | Characters | Source lines |"
        yield "| --- | ---: | ---: |"
        for name, (size, count) in library_examples.items():
            yield f"| `{name}` | {size} | {count} |"
    else:
        yield "\nSupply `--libraries` for unpaired examples from the separate library checkout."
    if missing is None:
        yield "\nSupply `--reference-tree` for the complete unmatched C# file list."
    yield "\n## Matched source files\n"
    for pair in pairs:
        yield f"### {pair.name}\n"
        yield f"{pair.contract} Reference source `{pair.source}`.\n"
        for label, side in (("C#", pair.original), ("Native", pair.native)):
            for name, text in side.files.items():
                yield f"**{label}** · `{name}`\n"
                width = max([3, *(len(span) + 1 for span in re.findall('`+', text))])
                fence = '`' * width
                yield f"{fence}kscript\n{text.rstrip()}\n{fence}\n"
    if missing is not None:
        yield f"\n## Pinned sample scripts without an extract ({len(missing)})\n"
        for name in missing:
            yield f"- `{name}`"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Exit 1 if any application exceeds 110%%")
    parser.add_argument("--report", type=Path, help="Write a detailed Markdown audit, including failures")
    parser.add_argument("--reference-tree", type=Path, help="Optional pinned C# tree for full coverage")
    parser.add_argument("--libraries", type=Path, help="Inventory unpaired kscript-libraries examples")
    args = parser.parse_args(argv)
    data = inventory(ROOT, args.reference_tree and args.reference_tree.resolve(),
                     args.libraries and args.libraries.resolve())
    pairs = data.pairs
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text("\n".join(report(*data)), encoding="utf-8")
    print(summary(pairs))
    for pair in pairs:
        if pair.failed:
            print(f"OVER {pair.name}: {pair.native.chars} native vs {pair.original.chars} original")
    print(f"{len(data.remaining)} unmatched native files, {data.total - data.covered} original sample scripts without extracts.")
    if data.library_examples:
        print(f"{len(data.library_examples)} unmatched kscript-libraries example files.")
    return int(args.check and any(pair.failed for pair in pairs))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Audit incomplete: {error}", file=sys.stderr)
        sys.exit(2)
