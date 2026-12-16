"""Re-run a reviewed set of C# samples and compare their migrated programs."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

import compatibility

ROOT = Path(__file__).resolve().parents[1]
CASES = ROOT / "examples/compatibility"
MATH = ROOT / "examples/mathlib"
SUITES = (
    "collections", "control-flow", "expression-operators", "fast-loops",
    "list-transformations", "map-updates", "money-literals", "native-values",
    "one-of-parameters", "recursion-and-scope", "size-limits",
    "text-and-collection-helpers", "typed-loops",
)
ERRORS = {
    "gcd(9007199254740992, 1)": ("Argument", "KS_THROW"),
    "lcm(9007199254740991, 2)": ("Argument", "KS_THROW"),
    "factorial(-1)": ("Argument", "KS_THROW"),
    "factorial(171)": ("Argument", "KS_THROW"),
    "gcd(12, 'NaN')": ("Type", "KS_TYPE"),
    "lcm('Infinity', 0)": ("Type", "KS_TYPE"),
}


def cases(root=CASES):
    data = json.loads((root / "cases.json").read_text(encoding="utf-8"))
    for folder in (root, root / "original"):
        if set(data) != {s.stem for s in folder.glob("*.kscript")} or not data:
            raise ValueError(f"Missing or unregistered parity example in {folder}")
    for name, row in data.items():
        # "kscript" records an intentional output change, such as 3.0 for a float.
        if (not re.fullmatch("[a-z0-9-]+", name)
                or not {"source", "stdout"} <= set(row) <= {"source", "stdout", "kscript"}
                or not all(isinstance(row[k], str) and row[k] for k in ("stdout", "kscript") if k in row)
                or not isinstance(row["source"], str)
                or not re.fullmatch(r"(samples/scripts|docs/methods)/[a-zA-Z0-9/_.-]+", row["source"])
                or ".." in row["source"].split("/")):
            raise ValueError(f"Invalid parity example {name}")
        original = (root / "original" / f"{name}.kscript").read_text(encoding="utf-8")
        if not original.startswith(f"// Adapted from {row['source']}\n"):
            raise ValueError(f"Incorrect source attribution in {name}")
    return data


def invoke(cwd, *args):
    return subprocess.run(args, check=False, capture_output=True, text=True, encoding="utf-8",
                          cwd=cwd, env=dict(os.environ, KSCRIPT_ENV="prod"), timeout=90)


def output(result, expected, label):
    # Universal newline mode normalises Windows line endings. Keep every other byte.
    if result.returncode or result.stderr or result.stdout != expected:
        raise ValueError(f"{label} diverged. Expected {expected[:250]!r}. "
                         f"Got exit {result.returncode}, {result.stdout[:250]!r}, {result.stderr[:400]!r}")


def suite_check(ref, original, work):
    suites = work / "suites"
    suites.mkdir()
    for name in SUITES:
        shutil.copyfile(ref / "samples/scripts/tests/language" / f"{name}.test.kscript",
                        suites / f"{name}.test.kscript")
    run = invoke(work, original, "test", suites)
    if (run.returncode or not re.search(r"Tests:\s+92 passed, 92 total\b", run.stdout)
            or not re.search(r"Files:\s+13 total\b", run.stdout)):
        raise ValueError(f"C# sample suite failed: {run.stdout[-500:]} {run.stderr[-300:]}")
    print("Pinned C# only: 92 checks across 13 unmodified suites passed")


def pair(work, name, original, migrated, legacy, cli, expected, locked=False, changed=None):
    flags = ["--locked"] if locked else []
    exe = work / (name + (".exe" if os.name == "nt" else ""))
    output(invoke(work, legacy, original), expected, f"{name} C#")
    expected = changed or expected
    output(invoke(work, cli, migrated, *flags), expected, f"{name} VM")
    build = invoke(work, cli, "build", migrated, "--out", exe, *flags)
    if build.returncode or build.stderr or not exe.is_file():
        raise ValueError(f"Cannot build {name}: {build.stdout[:500]} {build.stderr[:300]}")
    output(invoke(work, exe), expected, f"{name} standalone")
    print(f"Matched {name} on C#, VM and standalone")


def diagnostic(result, code):
    if result.returncode != 3 or result.stderr:
        return False
    data = json.loads(result.stdout)
    return ("result" not in data and data["diagnostics"][0]["code"] == code)


def rejection(work, legacy, cli, original, migrated, kind, code):
    cs = invoke(work, legacy, original)
    if cs.returncode != 3 or cs.stdout or f": {kind}:" not in cs.stderr:
        raise ValueError(f"Expected original {kind}, got {cs!r}")
    if not diagnostic(invoke(work, cli, "run", migrated), code):
        raise ValueError(f"VM did not reject {migrated.name} with {code}")
    exe = work / (migrated.stem + (".exe" if os.name == "nt" else ""))
    build = invoke(work, cli, "build", migrated, "--out", exe)
    if code in ("KS_TYPE", "KS_GROUP_CONFLICT"):
        if not diagnostic(build, code) or exe.exists():
            raise ValueError(f"Expected compile-time {code} for {migrated.name}")
        return
    if build.returncode or not exe.is_file():
        raise ValueError(f"Expected executable for {migrated.name}, got {build.stdout}")
    run = invoke(work, exe)
    if run.returncode != 3 or run.stdout or not run.stderr.startswith(code + " "):
        raise ValueError(f"Expected native {code} for {migrated.name}, got {run!r}")


def compare(ref, legacy, cli):
    inventory, files = compatibility.scan(ref)
    expected = json.loads((compatibility.BASELINE / "inventory.json").read_text(encoding="utf-8"))
    compatibility.verify(inventory, expected)
    ledger = json.loads((compatibility.BASELINE / "ledger.json").read_text(encoding="utf-8"))
    compatibility.check_ledger(ledger, files)
    fixtures = cases()
    known = set(files["sample scripts"] + files["method guides"])
    if any(row["source"] not in known for row in fixtures.values()):
        raise ValueError("A paired example lost its original source")
    print(f"Comparing with KScript {compatibility.REVISION}", flush=True)
    with tempfile.TemporaryDirectory(prefix="kscript-parity-") as tmp:
        work = Path(tmp)
        suite_check(ref, legacy, work)
        for name, row in fixtures.items():
            file = name + ".kscript"
            pair(work, name, CASES / "original" / file, CASES / file,
                 legacy, cli, row["stdout"], changed=row.get("kscript"))

        # The original import is relative. Copy only the reviewed integer library.
        old = work / "reference"
        (old / "integer-math").mkdir(parents=True)
        shutil.copyfile(ref / "libraries/integer-math/index.kscript", old / "integer-math/index.kscript")
        shutil.copyfile(MATH / "reference/main.kscript", old / "main.kscript")
        pair(work, "integer-math", old / "main.kscript", MATH / "main.kscript", legacy, cli,
             (MATH / "reference/output.txt").read_text(encoding="utf-8"), locked=True)
        new = work / "math"
        shutil.copytree(MATH / "packages", new / "packages")
        shutil.copyfile(MATH / "kscript.json", new / "kscript.json")
        for i, (call, (kind, code)) in enumerate(ERRORS.items()):
            file = f"invalid-{i}.kscript"
            (old / file).write_text(
                f'import "integer-math/index.kscript" as integers\necho @integers.{call}\n',
                encoding="utf-8")
            (new / file).write_text(
                f'import "orimovo/integer-math" as integers\necho integers.{call}\n',
                encoding="utf-8")
            rejection(work, legacy, cli, old / file, new / file, kind, code)
        conflict = work / "conflict.kscript"
        conflict.write_text("fn change(add|remove: string, notify: bool = true) {\n"
                            "    return notify ? 'notify' : 'silent'\n}\n"
                            "echo change(add: 'plan', remove: 'old')\n", encoding="utf-8")
        rejection(work, legacy, cli, ROOT / "tests/reference/conflict.kscript", conflict,
                  "Argument", "KS_GROUP_CONFLICT")
    print(f"Matched {len(fixtures) + 1} programs and {len(ERRORS) + 1} mapped failures. No divergences.")
    for feature, row in ledger.items():
        if row["status"] in {"deferred", "unsupported"}:
            print(f"Skipped {feature} ({row['status']}). {row['migration']}")
