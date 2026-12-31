"""Validate the release pins and plan a local version bump offline.

The installers name the newest final release, and one candidate for each number
that no final release has ended. A release candidate changes only the second."""
import argparse
import json
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parents[1]
FILES = ("Cargo.toml", "image/Cargo.toml", "Cargo.lock", "install.sh", "install.ps1")
NUMBER = r"(0|[1-9][0-9]*)"
VERSION = re.compile(rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-(alpha|beta|rc)\.{NUMBER})?")


def order(version):
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError("expected X.Y.Z optionally followed by -alpha.N, -beta.N or -rc.N")
    major, minor, patch, channel, serial = match.groups()
    core = int(major), int(minor), int(patch)
    serial = int(serial or 0)
    # The Windows updater uses System.Version and the shell updater compares in awk.
    if max(core) >= 2**31 or serial >= 2**53:
        raise ValueError("version component exceeds the installer range")
    return (*core, channel or "stable", serial)


def next_version(current, requested):
    old = order(current)
    if requested is None:
        return current
    major, minor, patch, channel, _ = old
    # Match Version::bump in src/version.rs, including promotion of a prerelease.
    result = {
        "major": f"{major + 1}.0.0",
        "minor": f"{major}.{minor + 1}.0",
        "patch": f"{major}.{minor}.{patch + 1 if channel == 'stable' else patch}",
    }.get(requested, requested)
    if order(result) <= old:
        raise ValueError(f"release version must be higher than {current}")
    return result


# The candidate lines of install.sh stand below this one, oldest first.
MARK = "    # Release candidates that no final release has ended, oldest first."


def candidates(text):
    """The candidate lines below MARK, and where they stand."""
    head = re.findall(rf"^{re.escape(MARK)}\n((?:    candidate=[^\r\n]*\n)*)", text, re.MULTILINE)
    found = re.findall(r"^[ \t]*candidate=(.*)$", text, re.MULTILINE)
    if len(head) != 1 or head[0].count("candidate=") != len(found):
        raise ValueError("install.sh needs its candidate lines below their comment, and nowhere else")
    ordered = sorted(found, key=order)
    if (found != ordered or any(order(version)[3] == "stable" for version in found)
            or len({order(version)[:3] for version in found}) != len(found)):
        raise ValueError("install.sh needs one release candidate for each number, oldest first")
    return found, head[0]


def pins(files, current):
    """The final release and the candidates that the installers name now."""
    found = re.findall(r"^[ \t]*version=([^\r\n]*)", files["install.sh"], re.MULTILINE)
    if len(found) != 1 or order(found[0])[3] != "stable":
        raise ValueError("install.sh needs one version line, with a final release")
    final, (newer, block) = found[0], candidates(files["install.sh"])
    if order(current)[3] == "stable":
        right = final == current and not newer
    else:
        right = order(final) < order(current) and newer[-1:] == [current]
    if not right:
        raise ValueError(f"install.sh does not name {current} as the release of Cargo.toml")
    return final, newer, block


def replace_pin(files, path, pattern, old, new):
    text = files[path]
    matches = list(re.finditer(pattern, text, re.MULTILINE))
    if len(matches) != 1 or matches[0][1] != old:
        raise ValueError(f"{path} needs exactly one matching pin for {old}")
    start, end = matches[0].span(1)
    files[path] = text[:start] + new + text[end:]


def plan(requested):
    files = {}
    for name in FILES:
        path = ROOT / name
        if path.resolve(strict=True) != path or not path.is_file() or path.stat().st_nlink != 1:
            raise ValueError(f"expected an unlinked regular file at {name}")
        files[name] = path.read_bytes().decode("utf-8")

    cargo = {path: tomllib.loads(files[path]) for path in ("Cargo.toml", "image/Cargo.toml", "Cargo.lock")}
    current = cargo["Cargo.toml"]["package"]["version"]
    target = next_version(current, requested)
    lock = cargo["Cargo.lock"]["package"]
    for path, name in (("Cargo.toml", "kscript"), ("image/Cargo.toml", "kscript-image")):
        package = cargo[path]["package"]
        entries = [item for item in lock if item["name"] == name]
        if package["name"] != name or package["version"] != current:
            raise ValueError(f"{path} must declare {name} {current}")
        if len(entries) != 1 or entries[0]["version"] != current or "source" in entries[0]:
            raise ValueError(f"Cargo.lock needs one local package for {name} {current}")
        version = r'version = "([^"\r\n]+)"\r?$'
        replace_pin(files, path, r'^\[package\]\r?\n(?:(?!\[)[^\n]*\n)*?' + version, current, target)
        replace_pin(files, "Cargo.lock", rf'^\[\[package\]\]\r?\nname = "{name}"\r?\n' + version,
                    current, target)
        package["version"] = entries[0]["version"] = target
    for path, expected in cargo.items():
        if tomllib.loads(files[path]) != expected:
            raise ValueError(f"unexpected edit to {path}")

    # Keep the literal release line readable by every updater's ^ *version= matcher.
    # Older updaters move everybody to what it says, so it names final releases.
    final, newer, block = pins(files, current)
    if not re.search(r"^ *version=", files["install.sh"], re.MULTILINE):
        raise ValueError("install.sh requires a space-indented version pin")
    new_final, new_newer = final, newer
    if target != current:
        core = order(target)[:3]
        if order(target)[3] == "stable":
            new_final = target
            new_newer = [version for version in newer if order(version)[:3] > core]
        else:
            new_newer = sorted([v for v in newer if order(v)[:3] != core] + [target], key=order)
    replace_pin(files, "install.sh", r"^[ \t]*(version=[^\r\n]*)", f"version={final}", f"version={new_final}")
    lines = "".join(f"    candidate={version}\n" for version in new_newer)
    files["install.sh"] = files["install.sh"].replace(f"{MARK}\n{block}", f"{MARK}\n{lines}")
    replace_pin(files, "install.ps1", r"(?i)^[ \t]*\$version[ \t]*=([^\r\n]*)", f" '{final}'", f" '{new_final}'")
    replace_pin(files, "install.ps1", r"(?i)^\$candidate[ \t]*=([^\r\n]*)",
                f" '{''.join(newer[-1:])}'", f" '{''.join(new_newer[-1:])}'")
    # A release installs the catalogue it was tested with, never "latest".
    pin = json.loads((ROOT / "catalogue.json").read_text(encoding="utf-8"))
    tag, digest = pin["tag"], pin["sha256"]
    if not re.fullmatch(r"catalog/[0-9]+[.][0-9]+", tag) or not re.fullmatch(r"[0-9a-f]{64}", digest):
        raise ValueError("catalogue.json needs a catalog/RUN.ATTEMPT tag and a SHA-256")
    # A final release and the newest candidate each keep their own catalogue.
    if order(target)[3] == "stable":
        names = (("install.sh", "pinned_tag", "pinned_sha256"),
                 ("install.ps1", r"\$pinnedTag", r"\$pinnedSha256"))
    else:
        names = (("install.sh", "candidate_tag", "candidate_sha256"),
                 ("install.ps1", r"\$candidateTag", r"\$candidateSha256"))
    for path, *keys in names:
        # A pin is a literal: --rc copies one into the other with a variable.
        value = r"=([^$\r\n]*)$" if path.endswith(".sh") else r" = '([^'\r\n]*)'"
        patterns = [rf"^ *{key}{value}" for key in keys]
        for pattern, value in zip(patterns, (tag, digest)):
            matches = list(re.finditer(pattern, files[path], re.MULTILINE))
            if len(matches) != 1:
                raise ValueError(f"{path} needs exactly one catalogue pin")
            start, end = matches[0].span(1)
            files[path] = files[path][:start] + value + files[path][end:]
    return target, files


def reviewed(folder):
    """What a person reviewed in the deployment's manifest and lock: all but the
    version and sums of kscript/server."""
    manifest, lock = (json.loads((folder / name).read_text(encoding="utf-8"))
                      for name in ("kscript.json", "kscript.command-deploy.lock"))
    manifest["dependencies"]["kscript/server"]["pin"] = None
    for name, entry in lock["files"].items():
        # The project's own manifest names the pin, so its sum moves with it.
        if entry["manifest"]["name"] is None:
            entry["manifest"]["sha256"] = None
        if name.startswith("libraries/kscript-server/"):
            entry["sha256"] = entry["manifest"]["sha256"] = entry["manifest"]["version"] = None
    return manifest, lock


def renews(old):
    if reviewed(ROOT / "site/deploy") != reviewed(old):
        raise ValueError("site/deploy changed in more than the version and sums of kscript/server")


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    choice = parser.add_mutually_exclusive_group(required=True)
    choice.add_argument("--current", action="count", default=0, help="validate and print the current release")
    choice.add_argument("--version", action="append", help="patch, minor, major or a higher version")
    choice.add_argument("--renews", type=Path, metavar="OLD",
                        help="refuse a site/deploy that differs from the folder OLD in more than a new kscript/server")
    parser.add_argument("--write", action="count", default=0, help="apply the planned version locally")
    args = parser.parse_args()
    if args.renews:
        try:
            renews(args.renews)
        except (OSError, KeyError, TypeError, ValueError) as error:
            parser.error(str(error))
        return
    if args.current + args.write > 1 or args.version and len(args.version) != 1:
        parser.error("use --current alone or --version once with optional --write")
    try:
        result, files = plan(args.version[0] if args.version else None)
        if args.write:
            for name, text in files.items():
                (ROOT / name).write_bytes(text.encode("utf-8"))
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.error(str(error))
    print(result)


if __name__ == "__main__":
    main()
