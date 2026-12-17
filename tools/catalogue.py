"""Select the library catalogue by release tag and SHA-256, never by commit.

catalogue.json names one immutable catalog/RUN.ATTEMPT release of
orimovo/kscript-libraries and the SHA-256 of its kscript-libraries-v1.json.
The catalogue pins the editor by its ideSha256 field. A signed release adds
kscript-registry-v1.json and .sig. A CLI built with
KSCRIPT_CATALOGUE_PUBLIC_KEY verifies that signature (dist.py and setup).

  catalogue.py check [--not-older-than FILE]   validate catalogue.json
  catalogue.py fetch --output DIR              download and verify the pin
  catalogue.py pin TAG                         download TAG, rewrite the pin
  catalogue.py fixture --output DIR            build the offline test catalogue
"""
import argparse
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
import sys
import urllib.request
from zipfile import ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
PIN = ROOT / "catalogue.json"
FIXTURES = ROOT / "tests" / "fixtures" / "catalogue"
RELEASES = "https://github.com/orimovo/kscript-libraries/releases/download"
REGISTRY = "orimovo/kscript-libraries"
CATALOG = "kscript-libraries-v1.json"
EDITOR = "kscript-ide.vsix"
INDEX = "kscript-registry-v1.json"
SIGNATURE = "kscript-registry-v1.sig"
LIMITS = {"SHA256SUMS": 65536, CATALOG: 4 * 1024 * 1024, EDITOR: 131072, INDEX: 16384, SIGNATURE: 64}
TAG = re.compile(r"catalog/([1-9][0-9]*)[.]([1-9][0-9]*)")
DIGEST = re.compile(r"[0-9a-f]{64}")


def tag_number(tag):
    match = TAG.fullmatch(tag) if isinstance(tag, str) else None
    if not match:
        raise ValueError(f"Expected a catalog/RUN.ATTEMPT tag, not {tag!r}")
    return int(match[1]), int(match[2])


def load_pin(path=PIN):
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(data, dict) or sorted(data) != ["sha256", "tag"]:
        raise ValueError("catalogue.json must contain exactly tag and sha256")
    tag_number(data["tag"])
    if not isinstance(data["sha256"], str) or not DIGEST.fullmatch(data["sha256"]):
        raise ValueError("catalogue.json sha256 must be 64 lowercase hex digits")
    return data


def write_pin(tag, digest, path=PIN):
    text = json.dumps({"tag": tag, "sha256": digest}, indent=2) + "\n"
    Path(path).write_text(text, encoding="utf-8")


def check_not_older(pin, previous):
    """A release or a raise never moves the catalogue to an earlier tag."""
    if tag_number(pin["tag"]) < tag_number(previous["tag"]):
        raise ValueError(f"Catalogue downgrade from {previous['tag']} to {pin['tag']}")
    if pin["tag"] == previous["tag"] and pin["sha256"] != previous["sha256"]:
        raise ValueError(f"{pin['tag']} changed digest. Tags are immutable")


def download(tag, name, opener=urllib.request.urlopen):
    limit = LIMITS[name]
    request = urllib.request.Request(f"{RELEASES}/{tag}/{name}", headers={"User-Agent": "kscript-catalogue"})
    with opener(request, timeout=60) as response:
        if not response.geturl().startswith("https://"):
            raise ValueError(f"Refusing a non-HTTPS redirect for {name}")
        data = response.read(limit + 1)
    if not 0 < len(data) <= limit:
        raise ValueError(f"Missing or oversized {name}")
    return data


def checksums(text):
    entries = {}
    for line in text.decode("ascii").splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9._-]+)", line)
        if not match or match[2] in entries:
            raise ValueError("Invalid or duplicate SHA256SUMS entry")
        entries[match[2]] = match[1]
    return entries


def verify(pin, files):
    """Check one release against the pin. Returns the files to install."""
    catalogue = files[CATALOG]
    if sha256(catalogue).hexdigest() != pin["sha256"]:
        raise ValueError(f"{CATALOG} does not match the digest pinned for {pin['tag']}")
    data = json.loads(catalogue)
    if data.get("schemaVersion") != 1 or not isinstance(data.get("files"), dict):
        raise ValueError("Unsupported catalogue schema")
    if data.get("ideSha256") != sha256(files[EDITOR]).hexdigest():
        raise ValueError(f"{EDITOR} does not match the catalogue")
    sums = checksums(files["SHA256SUMS"])
    for name in (CATALOG, EDITOR):
        if sums.get(name) != sha256(files[name]).hexdigest():
            raise ValueError(f"SHA256SUMS disagrees for {name}")
    tags = {a.get("tag") for a in data.get("artifacts", {}).values() if isinstance(a, dict)}
    if tags - {pin["tag"]}:
        raise ValueError("Catalogue artifacts name a different release tag")
    signed = INDEX in sums
    if signed != (SIGNATURE in sums) or signed != (INDEX in files):
        raise ValueError("A signed release needs both its index and signature")
    if os.environ.get("KSCRIPT_CATALOGUE_PUBLIC_KEY") and not signed:
        raise ValueError(f"{pin['tag']} is unsigned but this build requires a signature")
    keep = {CATALOG: catalogue, EDITOR: files[EDITOR]}
    if signed:
        for name in (INDEX, SIGNATURE):
            if sums[name] != sha256(files[name]).hexdigest():
                raise ValueError(f"SHA256SUMS disagrees for {name}")
        index = json.loads(files[INDEX])
        # The CLI verifies the Ed25519 signature. Catch a moved tag here too.
        if index.get("registry") != REGISTRY or index.get("tag") != pin["tag"] \
                or index.get("sha256", {}).get(CATALOG) != pin["sha256"]:
            raise ValueError("Signed index does not name the pinned tag and digest")
        if len(files[SIGNATURE]) != 64:
            raise ValueError("Invalid signature length")
        keep.update({INDEX: files[INDEX], SIGNATURE: files[SIGNATURE]})
    return keep


def fetch(pin, output, opener=urllib.request.urlopen):
    files = {name: download(pin["tag"], name, opener) for name in ("SHA256SUMS", CATALOG, EDITOR)}
    if INDEX in checksums(files["SHA256SUMS"]):
        for name in (INDEX, SIGNATURE):
            files[name] = download(pin["tag"], name, opener)
    keep = verify(pin, files)
    output.mkdir(parents=True, exist_ok=True)
    for name in (CATALOG, EDITOR, INDEX, SIGNATURE):
        path = output / name
        if path.is_symlink():
            raise ValueError(f"Refusing linked {path}")
        if name in keep:
            path.write_bytes(keep[name])
        elif path.exists():
            path.unlink()  # Never pair a stale signature with this catalogue.
    return keep


def fixture_editor(version):
    """A deterministic stand-in VSIX. Tests check its digest, never install it."""
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        entry = ZipInfo("extension/package.json", date_time=(1980, 1, 1, 0, 0, 0))
        archive.writestr(entry, json.dumps({"publisher": "orimovo", "name": "kscript-ide", "version": version}))
    return buffer.getvalue()


def fixture(output, fixtures=FIXTURES):
    """Build the offline test catalogue in the release format.

    Each package directory contains kscript.json and src/*.kscript. Starter
    files live under starter/. Every byte comes from tests/fixtures.
    """
    files = {}
    packages = fixtures / "packages"
    for folder in sorted(packages.iterdir()):
        if folder.is_symlink() or not folder.is_dir() or not re.fullmatch(r"kscript-[a-z][a-z0-9-]*", folder.name):
            raise ValueError(f"Invalid fixture package {folder.name}")
        manifest = json.loads((folder / "kscript.json").read_text(encoding="utf-8"))
        if manifest.get("name") != "kscript/" + folder.name.removeprefix("kscript-"):
            raise ValueError(f"Fixture identity mismatch in {folder.name}")
        for path in sorted(folder.rglob("*")):
            if path.is_symlink():
                raise ValueError(f"Symlink in fixture {path}")
            if path.is_file():
                files[f"{folder.name}/{path.relative_to(folder).as_posix()}"] = path.read_bytes().decode("utf-8")
    starter = fixtures / "starter"
    for path in sorted(starter.rglob("*")) if starter.is_dir() else ():
        if path.is_file() and not path.is_symlink():
            files[path.relative_to(starter).as_posix()] = path.read_bytes().decode("utf-8")
    vsix = fixture_editor(json.loads(files["kscript-ide/kscript.json"])["version"])
    # "fixture" lets tests tell this catalogue from a release (tests/support).
    catalog = {"schemaVersion": 1, "fixture": True, "ideSha256": sha256(vsix).hexdigest(), "files": files}
    payload = json.dumps(catalog, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8")
    output.mkdir(parents=True, exist_ok=True)
    (output / CATALOG).write_bytes(payload)
    (output / EDITOR).write_bytes(vsix)
    (output / "SHA256SUMS").write_text(
        f"{sha256(payload).hexdigest()}  {CATALOG}\n{sha256(vsix).hexdigest()}  {EDITOR}\n", encoding="ascii")
    return output / CATALOG


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check")
    check.add_argument("--not-older-than", type=Path)
    fetcher = commands.add_parser("fetch")
    fetcher.add_argument("--output", type=Path, required=True)
    # The compatibility job tests a newer release before anything pins it.
    fetcher.add_argument("--tag", help="test an unpinned tag, trusting its SHA256SUMS")
    commands.add_parser("newest").add_argument("tags", nargs="*")
    commands.add_parser("pin").add_argument("tag")
    commands.add_parser("fixture").add_argument("--output", type=Path, required=True)
    args = parser.parse_args(argv)
    if args.command == "fixture":
        print(fixture(args.output))
        return
    if args.command == "pin":
        current = load_pin()
        files = {name: download(args.tag, name) for name in ("SHA256SUMS", CATALOG, EDITOR)}
        candidate = {"tag": args.tag, "sha256": sha256(files[CATALOG]).hexdigest()}
        check_not_older(candidate, current)
        if INDEX in checksums(files["SHA256SUMS"]):
            for name in (INDEX, SIGNATURE):
                files[name] = download(args.tag, name)
        verify(candidate, files)
        write_pin(candidate["tag"], candidate["sha256"])
        print(f"{candidate['tag']} {candidate['sha256']}")
        return
    if args.command == "newest":
        # Highest catalog/RUN.ATTEMPT among the given tags, ignoring others.
        valid = [t for t in args.tags if TAG.fullmatch(t)]
        if not valid:
            raise ValueError("No catalog/RUN.ATTEMPT release")
        print(max(valid, key=tag_number))
        return
    pin = load_pin()
    if args.command == "fetch" and args.tag:
        tag_number(args.tag)
        sums = checksums(download(args.tag, "SHA256SUMS"))
        if CATALOG not in sums:
            raise ValueError(f"{args.tag} lists no {CATALOG}")
        pin = {"tag": args.tag, "sha256": sums[CATALOG]}
    if args.command == "check":
        if args.not_older_than:
            check_not_older(pin, load_pin(args.not_older_than))
        print(f"{pin['tag']} {pin['sha256']}")
    else:
        fetch(pin, args.output)
        print(f"Verified {pin['tag']} into {args.output}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError) as error:
        sys.exit(f"catalogue: {error}")
