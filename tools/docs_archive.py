"""Frozen documentation sets: `/docs/X.Y.Z/` as a reproducible archive.

A release builds its set once, packs it as `kscript-docs-X.Y.Z.tar.gz` and
attaches it to the release. Every later deploy restores the archive and checks
its SHA-256 from `versions.json`. It never rebuilds an old release.
"""
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import tarfile

VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
MAX_FILES = 20000
MAX_BYTES = 256 * 1024 * 1024


def name(version):
    if not VERSION.fullmatch(version):
        raise ValueError("Expected a numeric X.Y.Z version")
    return f"kscript-docs-{version}.tar.gz"


def pack(files, version):
    """The archive bytes and SHA-256 of every `/docs/X.Y.Z/` file in `files`."""
    name(version)
    prefix = f"/docs/{version}/"
    chosen = {url: data for url, data in files.items() if url.startswith(prefix)}
    if not chosen:
        raise ValueError(f"No files under {prefix}")
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.PAX_FORMAT) as archive:
        for url in sorted(chosen):
            member = url[1:] + ("index.html" if url.endswith("/") else "")
            info = tarfile.TarInfo(member)
            info.size, info.mtime, info.mode = len(chosen[url]), 0, 0o644
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            archive.addfile(info, io.BytesIO(chosen[url]))
    packed = io.BytesIO()
    # A fixed header time keeps the bytes, and so the digest, reproducible.
    with gzip.GzipFile(fileobj=packed, mode="wb", mtime=0, compresslevel=9) as stream:
        stream.write(raw.getvalue())
    data = packed.getvalue()
    return data, hashlib.sha256(data).hexdigest()


def unpack(data, sha256, version):
    """`{url: bytes}` from an archive whose digest and member names are checked."""
    name(version)
    if not re.fullmatch(r"[0-9a-f]{64}", sha256 or ""):
        raise ValueError("Missing archive digest")
    if hashlib.sha256(data).hexdigest() != sha256:
        raise ValueError(f"Archive digest mismatch for {version}")
    prefix = f"docs/{version}/"
    files, total = {}, 0
    try:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            for member in archive:
                parts = member.name.split("/")
                if (not member.isreg() or not member.name.startswith(prefix) or ".." in parts or "" in parts
                        or member.name.startswith("/") or "\\" in member.name or len(files) >= MAX_FILES):
                    raise ValueError(f"Unexpected archive member for {version}")
                total += member.size
                if total > MAX_BYTES:
                    raise ValueError(f"Archive for {version} is too large")
                url = "/" + member.name
                if url.endswith("/index.html"):
                    url = url.removesuffix("index.html")
                if url in files:
                    raise ValueError(f"Duplicate archive member for {version}")
                files[url] = archive.extractfile(member).read()
    except (tarfile.TarError, OSError, EOFError) as error:
        raise ValueError(f"Unreadable archive for {version}") from error
    if f"/docs/{version}/" not in files:
        raise ValueError(f"Archive for {version} has no index page")
    return files


def versions_entries(path):
    """Version entries from a previous `/docs/versions.json`, without `latest`."""
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    return [item for item in data["versions"] if VERSION.fullmatch(str(item.get("version", "")))]
