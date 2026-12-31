"""Select the library catalogue by release tag and SHA-256, never by commit.

catalogue.json names one immutable catalog/RUN.ATTEMPT release of
orimovo/kscript-libraries and the SHA-256 of its kscript-libraries-v1.json.
The catalogue pins the editor by its ideSha256 field. A signed release adds
kscript-registry-v1.json and .sig. A CLI built with
KSCRIPT_CATALOGUE_PUBLIC_KEY verifies that signature (dist.py and setup).

  catalogue.py check [--not-older-than FILE]   validate catalogue.json
  catalogue.py fetch --output DIR              download and verify the pin
  catalogue.py fetch --services --output DIR   also kscript-services of this machine
  catalogue.py pin TAG                         download TAG, rewrite the pin
  catalogue.py release TAG...                  pin the newest signed TAG, for a release
"""
import argparse
from hashlib import sha256
import http.client
import json
import os
import platform
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
PIN = ROOT / "catalogue.json"
RELEASES = "https://github.com/orimovo/kscript-libraries/releases/download"
REGISTRY = "orimovo/kscript-libraries"
CATALOG = "kscript-libraries-v1.json"
EDITOR = "kscript-ide.vsix"
INDEX = "kscript-registry-v1.json"
SIGNATURE = "kscript-registry-v1.sig"
# Every library of the release, which a developer setup carries.
BUNDLE = "kscript-bundle-v1.zip"
RIGHTS = "kscript-rights-v1.json"
# What a signed index can name beside the catalogue.
LISTS = (RIGHTS, "kscript-packages-v1.json", "kscript-withdrawn-v1.json", "kscript-rights-v2.json")
LIMITS = {"SHA256SUMS": 65536, CATALOG: 16 * 1024 * 1024, EDITOR: 131072, INDEX: 16384, SIGNATURE: 64,
          **dict.fromkeys(LISTS, 262144), "kscript-packages-v1.json": 4 * 1024 * 1024, BUNDLE: 32 * 1024 * 1024}
SERVICES_LIMIT = 32 * 1024 * 1024
SERVICES = "kscript-services" + (".exe" if os.name == "nt" else "")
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
    """A release file is fixed, so a lost connection, a server fault and a 404 get three more tries, each
    after a longer pause: GitHub has answered 404 for a file that was there. Any other answer, or a file
    that is refused, gets none. The last reason is the one raised."""
    for wait in (2, 5, 15, None):
        try:
            return download_once(tag, name, opener)
        except urllib.error.HTTPError as error:
            if error.code < 500 and error.code != 404 or wait is None:
                raise
        except (OSError, http.client.HTTPException):
            if wait is None:
                raise
        time.sleep(wait)


def download_once(tag, name, opener):
    limit = LIMITS.get(name, SERVICES_LIMIT)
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
        # A list that the index does not name is not taken.
        for name in LISTS:
            listed = index.get("sha256", {}).get(name)
            if listed is not None:
                if sha256(files.get(name, b"")).hexdigest() != listed:
                    raise ValueError(f"{name} does not match the signed index")
                keep[name] = files[name]
    return keep


# The DER prefix of an Ed25519 public key, before its 32 bytes.
ED25519_DER = bytes.fromhex("302a300506032b6570032100")


def check_signature(index, signature, key):
    """The publisher signed this index. OpenSSL 3 checks it, as in the CLI."""
    with tempfile.TemporaryDirectory() as directory:
        folder = Path(directory)
        for name, data in (("key", ED25519_DER + bytes.fromhex(key)), ("index", index), ("signature", signature)):
            (folder / name).write_bytes(data)
        done = subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-pubin", "-keyform", "DER", "-inkey", folder / "key",
             "-rawin", "-in", folder / "index", "-sigfile", folder / "signature"],
            capture_output=True, timeout=60)
    if done.returncode:
        raise ValueError("The publisher did not sign this release index")


def add_lists(tag, files, opener=urllib.request.urlopen):
    """Downloads too each list that the index of `files` names."""
    listed = json.loads(files[INDEX]).get("sha256", {}) if INDEX in files else {}
    for name in LISTS:
        if name in listed:
            files[name] = download(tag, name, opener)


def select(tags, current, key, opener=urllib.request.urlopen):
    """The pin of the newest signed release that is not older than `current`.

    A release without a signature is passed over. One with a signature that
    does not verify stops the choice, so no older release takes its place."""
    if not DIGEST.fullmatch(key or ""):
        raise ValueError("Set KSCRIPT_CATALOGUE_PUBLIC_KEY to the publisher key")
    lowest = tag_number(current["tag"])
    newer = {tag for tag in tags if TAG.fullmatch(tag) and tag_number(tag) >= lowest}
    for tag in sorted(newer | {current["tag"]}, key=tag_number, reverse=True):
        sums = download(tag, "SHA256SUMS", opener)
        if INDEX not in checksums(sums):
            continue
        files = {"SHA256SUMS": sums}
        for name in (CATALOG, EDITOR, INDEX, SIGNATURE):
            files[name] = download(tag, name, opener)
        add_lists(tag, files, opener)
        pin = {"tag": tag, "sha256": sha256(files[CATALOG]).hexdigest()}
        check_not_older(pin, current)
        verify(pin, files)
        check_signature(files[INDEX], files[SIGNATURE], key)
        return pin
    raise ValueError(f"No signed catalogue release at or above {current['tag']}")


def services_asset():
    """The name of the kscript-services release asset for this machine."""
    system = {"Linux": "linux", "Darwin": "macos", "Windows": "windows"}.get(platform.system())
    cpu = {"x86_64": "x64", "amd64": "x64", "x64": "x64",
           "aarch64": "arm64", "arm64": "arm64"}.get(platform.machine().lower())
    if not system or not cpu:
        raise ValueError(f"No kscript-services for {platform.system()} {platform.machine()}")
    return f"kscript-services-{system}-{cpu}" + (".exe" if system == "windows" else "")


def services(pin, files, opener):
    """The program the signed index of a verified release names, and no other."""
    if INDEX not in files:
        return None
    name = services_asset()
    listed = json.loads(files[INDEX])["sha256"].get(name)
    data = download(pin["tag"], name, opener)
    if sha256(data).hexdigest() != listed:
        raise ValueError(f"{name} does not match the signed index of {pin['tag']}")
    return data


def fetch(pin, output, opener=urllib.request.urlopen, with_services=False, *, cache=None):
    # The pin alone does not cover the registry index and signature.
    sums = download(pin["tag"], "SHA256SUMS", opener)
    files = {"SHA256SUMS": sums}
    from ci_downloads import asset
    names = [CATALOG, EDITOR]
    if INDEX in checksums(sums):
        names.extend((INDEX, SIGNATURE))
    for name in names:
        if cache and not with_services:
            files[name] = asset(cache, name, LIMITS[name], lambda: download(pin["tag"], name, opener))
        else:
            files[name] = download(pin["tag"], name, opener)
    add_lists(pin["tag"], files, opener)
    keep = verify(pin, files)
    named = json.loads(keep[INDEX])["sha256"].get(BUNDLE) if INDEX in keep else None
    if named:
        if cache and not with_services:
            keep[BUNDLE] = asset(cache, BUNDLE, LIMITS[BUNDLE], lambda: download(pin["tag"], BUNDLE, opener))
        else:
            keep[BUNDLE] = download(pin["tag"], BUNDLE, opener)
        if sha256(keep[BUNDLE]).hexdigest() != named:
            raise ValueError(f"{BUNDLE} does not match the signed index")
    program = services(pin, keep, opener) if with_services else None
    if program:
        keep[SERVICES] = program
    output.mkdir(parents=True, exist_ok=True)
    for name in (CATALOG, EDITOR, INDEX, SIGNATURE, *LISTS, BUNDLE, SERVICES):
        path = output / name
        if path.is_symlink():
            raise ValueError(f"Refusing linked {path}")
        if name in keep:
            path.write_bytes(keep[name])
            if name == SERVICES:
                path.chmod(0o755)
        elif path.exists():
            path.unlink()  # Never pair a stale signature with this catalogue.
    return keep


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check")
    check.add_argument("--not-older-than", type=Path)
    fetcher = commands.add_parser("fetch")
    fetcher.add_argument("--output", type=Path, required=True)
    # The compatibility job tests a newer release before anything pins it.
    fetcher.add_argument("--tag", help="test an unpinned tag, trusting its SHA256SUMS")
    fetcher.add_argument("--services", action="store_true", help="also kscript-services, for packaging")
    commands.add_parser("newest").add_argument("tags", nargs="*")
    commands.add_parser("pin").add_argument("tag")
    commands.add_parser("release").add_argument("tags", nargs="*")
    args = parser.parse_args(argv)
    if args.command == "pin":
        current = load_pin()
        files = {name: download(args.tag, name) for name in ("SHA256SUMS", CATALOG, EDITOR)}
        candidate = {"tag": args.tag, "sha256": sha256(files[CATALOG]).hexdigest()}
        check_not_older(candidate, current)
        if INDEX in checksums(files["SHA256SUMS"]):
            for name in (INDEX, SIGNATURE):
                files[name] = download(args.tag, name)
        add_lists(args.tag, files)
        verify(candidate, files)
        write_pin(candidate["tag"], candidate["sha256"])
        print(f"{candidate['tag']} {candidate['sha256']}")
        return
    if args.command == "release":
        pin = select(args.tags, load_pin(), os.environ.get("KSCRIPT_CATALOGUE_PUBLIC_KEY"))
        write_pin(pin["tag"], pin["sha256"])
        print(f"{pin['tag']} {pin['sha256']}")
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
        cache = None if args.tag or args.services else os.environ.get("KSCRIPT_TEST_DOWNLOADS")
        fetch(pin, args.output, with_services=args.services, cache=cache)
        print(f"Verified {pin['tag']} into {args.output}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, http.client.HTTPException) as error:
        sys.exit(f"catalogue: {error}")
