"""Check the source inventory and migration ledger against the original KScript tree."""
import argparse
import difflib
from fnmatch import fnmatchcase
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

BASELINE = Path(__file__).resolve().parents[1] / "tests/compatibility"
REVISION = "6e7ff4127702ed66397373fea0394cd889768e38"
# Match repository-relative paths in order. fnmatch's * includes directory separators.
GROUPS = {
    "sample scripts": ("samples/*.kscript",),
    "sample XML": ("samples/*.ks.xml",),
    "sample templates": ("samples/*.html",),
    "runtime test sources": ("KScript.Tests/*.cs",),
    "language test sources": ("KScript.Language.Tests/*.cs",),
    "test project scripts": ("KScript.Tests/*.kscript", "KScript.Language.Tests/*.kscript"),
    "library sources": ("libraries/*.kscript", "libraries/*/kscript.json"),
    "site providers": ("site/providers/*.kscript",),
    "method guides": ("docs/methods/*.md",),
    "documentation generator": ("KScript.Docs/*.cs", "site/_docs/export.json"),
    "other C# sources": ("KScript*/*.cs",),
}
STATUSES = {"preserved", "changed", "deferred", "unsupported"}


def group_for(name):
    for group, patterns in GROUPS.items():
        if any(fnmatchcase(name, pattern) for pattern in patterns):
            return group
    return None


def scan(root):
    """Read source files only. The reference may be an unpacked archive or a built checkout."""
    if (root / ".git").exists():
        head = subprocess.check_output(["git", "-C", root, "rev-parse", "HEAD"], text=True).strip()
        if head != REVISION:
            raise ValueError(f"expected reference {REVISION}, found {head}")

    paths = {group: [] for group in GROUPS}
    for directory, dirs, files in os.walk(root):
        dirs[:] = [name for name in dirs if name not in {".git", "bin", "obj"}]
        for filename in files:
            path = Path(directory) / filename
            name = path.relative_to(root).as_posix()
            group = group_for(name)
            if group:
                if path.is_symlink() or not path.is_file():
                    raise ValueError(f"expected regular source file: {name}")
                paths[group].append(name)

    # These patterns describe the declaration styles in the pinned sources.
    # Hash every selected file, including declarations outside those styles.
    registrations = {
        "runtime packages": ("*Package.cs", r'public override string Name => "(KScript\.\w+)";'),
        "native registrations": ("*/Natives/NativeTypeRegistry.cs", r"^\s*new (\w+Type)\(\),"),
        "sample refinements": ("samples/scripts/natives/*.kscript", r"^type (\w+) with "),
        "site providers": ("site/providers/*.kscript", r"^type (\w+) extends Provider"),
    }
    names = {key: [] for key in registrations}
    exports = {}
    groups = {}
    for group, files in paths.items():
        if not files:
            raise ValueError(f"missing reference sources for {group}")
        digest = hashlib.sha256()
        for name in sorted(files):
            data = (root / name).read_bytes().replace(b"\r\n", b"\n")
            digest.update(name.encode() + b"\0" + hashlib.sha256(data).digest())
            for key, (pattern, expression) in registrations.items():
                if fnmatchcase(name, pattern):
                    names[key].extend(re.findall(expression, data.decode("utf-8-sig"), re.M))
            if fnmatchcase(name, "libraries/*/index.kscript"):
                exports[Path(name).parent.name] = re.findall(
                    r"^/// @public\nfn (\w+\([^)]*\))", data.decode("utf-8-sig"), re.M)
        groups[group] = {"files": len(files), "sha256": digest.hexdigest()}
    return {"revision": REVISION, "groups": groups, **names, "library exports": exports}, paths


def check_ledger(ledger, paths=None):
    if not isinstance(ledger, dict):
        raise ValueError("expected a migration ledger keyed by feature")
    seen, statuses = set(), set()
    for feature, row in ledger.items():
        if not (feature.strip() and isinstance(row, dict)
                and set(row) == {"fixture", "migration", "status"}
                and all(isinstance(value, str) and value.strip() for value in row.values())
                and row["status"] in STATUSES):
            raise ValueError(f"{feature}: invalid migration decision")
        fixture = row["fixture"]
        group = group_for(fixture)
        if not group or (paths is not None and fixture not in paths[group]):
            raise ValueError(f"{feature}: missing reference fixture {fixture}")
        seen.add(group)
        statuses.add(row["status"])
    if missing := (GROUPS.keys() - seen) | (STATUSES - statuses):
        raise ValueError(f"missing ledger coverage: {sorted(missing)}")


def verify(actual, expected):
    if expected != actual:
        before, after = (json.dumps(item, indent=2).splitlines() for item in (expected, actual))
        diff = difflib.unified_diff(before, after, "inventory.json", "reference", lineterm="")
        raise ValueError("reference inventory drift\n" + "\n".join(diff))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="Root of the pinned C# checkout or archive")
    parser.add_argument("--snapshot", action="store_true", help="Print inventory JSON for review")
    args = parser.parse_args()
    actual, paths = scan(args.reference)
    if args.snapshot:
        print(json.dumps(actual, indent=2))
        return
    verify(actual, json.loads((BASELINE / "inventory.json").read_text(encoding="utf-8")))
    ledger = json.loads((BASELINE / "ledger.json").read_text(encoding="utf-8"))
    check_ledger(ledger, paths)
    total = sum(len(files) for files in paths.values())
    print(f"Verified {total} reference files and {len(ledger)} migration rows against {REVISION}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
