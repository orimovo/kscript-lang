"""Raw downloads for hosted macOS tests. Callers must verify the returned bytes."""
import os
from pathlib import Path
import stat


def asset(mode, name, limit, download):
    """A missing file falls back to HTTPS. Refuse malformed cache entries."""
    root = Path(os.environ["RUNNER_TEMP"]) / "kscript-test-downloads"
    if root.is_symlink() or name in ("", ".", "..") or Path(name).name != name:
        raise ValueError(f"Invalid test download path for {name}")
    path = root / name
    if mode == "write":
        data = download()
        if not 0 < len(data) <= limit:
            raise ValueError(f"Missing or oversized {name}")
        root.mkdir(mode=0o700, exist_ok=True)
        with path.open("xb") as out:
            out.write(data)
        return data
    if mode != "read":
        raise ValueError("Unknown test download mode")
    try:
        entry = path.lstat()
    except FileNotFoundError:
        return download()
    if not stat.S_ISREG(entry.st_mode) or entry.st_nlink != 1 or not 0 < entry.st_size <= limit:
        raise ValueError(f"Invalid cached {name}")
    with path.open("rb") as source:
        data = source.read(limit + 1)
    if len(data) != entry.st_size:
        raise ValueError(f"Size changed for cached {name}")
    return data
