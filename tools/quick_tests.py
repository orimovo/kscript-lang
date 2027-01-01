"""Add directly changed integration modules and matching source stems to the PR smoke tests."""
from pathlib import Path
import re
import subprocess


def selected(paths, tests=Path("tests")):
    names = {"cli", "diagnostics"}
    for path in paths:
        if path.startswith(("src/", "tests/")) and path.endswith(".rs"):
            stem = Path(path).stem
            if re.fullmatch(r"[A-Za-z0-9_]+", stem) and (tests / f"{stem}.rs").is_file():
                names.add(stem)
    samples = ("examples/samples/", "tests/samples/", "tools/samples.py")
    if any(path.startswith(samples) for path in paths) and (tests / "sample_parity.rs").is_file():
        names.add("sample_parity")
    return "kind(bin) | test(/^(" + "|".join(sorted(names)) + ")::/)"


if __name__ == "__main__":
    paths = subprocess.check_output(["git", "diff", "--name-only", "-z", "HEAD^1", "HEAD"])
    print(selected(paths.decode(errors="replace").split("\0")))
