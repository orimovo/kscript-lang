"""Build the static web root: the home and error pages from the locked KScript
site, and the documentation from `kscript docs --export`."""
import argparse
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote, urljoin, urlsplit

import site_versions

ROOT = Path(__file__).resolve().parents[1]
# Site files the documentation links to. They are copied beside each docs tree
# so an archived version keeps the styles and fonts it was released with.
# The pages main.kscript writes beside the homepage, each written as <name>.html (the write grant is one flat folder).
PAGES = ("download", "releases", "benchmarks")
# The installers, served at the site's root exactly as the repository has them.
INSTALLERS = ("install.sh", "install.ps1")
THEME = ("docs-base.css", "docs-theme.css", "docs-menu.js", "native.css", "favicon.svg", "LICENSE.txt")


def read(path):
    if path.is_symlink():
        raise ValueError(f"Unexpected symbolic link: {path}")
    return path.read_text(encoding="utf-8")


def checked_file(root, path):
    resolved = path.resolve()
    if not resolved.is_relative_to(root) or not resolved.is_file():
        raise ValueError(f"Missing or outside the repository: {path}")
    return resolved


def stage(root, project):
    cli = Path(os.environ.get("KSCRIPT_CLI", root / "target/debug/kscript")).resolve()
    # CI reads the verified catalogue that catalogue.json pins. A local
    # kscript-libraries checkout still works through KSCRIPT_LIBRARIES.
    catalogue = os.environ.get("KSCRIPT_CATALOG")
    files = None
    if catalogue and "KSCRIPT_LIBRARIES" not in os.environ:
        files = json.loads(Path(catalogue).read_bytes())["files"]
    libraries = Path(os.environ.get("KSCRIPT_LIBRARIES", root.parent / "kscript-libraries/libraries")).resolve()
    # The graph lock checks the staged site and the exact upstream module bytes.
    for name in ("kscript.json", "kscript.lock", "main.kscript"):
        shutil.copyfile(checked_file(root, root / "site" / name), project / name)
    (project / "_components").mkdir()
    for path in (root / "site/_components").glob("*.kscript"):
        shutil.copyfile(checked_file(root, path), project / "_components" / path.name)
    for package in ("kscript-convert", "kscript-csv", "kscript-html", "kscript-io", "kscript-markdown", "kscript-view"):
        for name in ("kscript.json", "src/index.kscript"):
            path = project / package / name
            path.parent.mkdir(exist_ok=True, parents=True)
            if files is not None:
                # Keep the original bytes. The site lock hashes them.
                path.write_bytes(files[f"{package}/{name}"].encode("utf-8"))
            else:
                shutil.copyfile(checked_file(libraries, libraries / package / name), path)
    return cli


def refresh_lock(root):
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        cli = stage(root, project)
        subprocess.run([cli, "lock", "main.kscript"], cwd=project, check=True, timeout=90)
        shutil.copyfile(project / "kscript.lock", root / "site/kscript.lock")


def site_assets(root, files, assets, version):
    """The shared site files, served at /assets/."""
    directory = root / "site/assets"
    for path in sorted(directory.rglob("*")):
        if path.is_symlink() or path.name.startswith("."):
            raise ValueError(f"Unexpected site asset: {path}")
        if path.is_dir():
            continue
        if path.suffix not in {".css", ".js", ".svg", ".txt", ".woff2", ".png", ".webp"}:
            raise ValueError(f"Unexpected site asset: {path}")
        name = path.relative_to(directory).as_posix()
        data = checked_file(root, path).read_bytes()
        if version and path.suffix == ".css":
            data = data.replace(b"/assets/fonts/", (assets + "fonts/").encode())
        files[assets + name] = data


def published(releases):
    """The native releases' versions, newest first, from the folder tools/site_releases.py wrote."""
    listed = Path(releases) / "releases.txt" if releases else None
    if not listed or listed.is_symlink() or not listed.is_file():
        return []
    rows = (line.split("|")[0] for line in listed.read_text(encoding="utf-8").splitlines())
    return [v for v in rows if re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", v)]


def docs_tree(root, files, version, versions, latest):
    """Run `kscript docs --export` and add its pages under /docs/ or /docs/X.Y.Z/."""
    docs = f"/docs/{version}/" if version else "/docs/"
    assets = docs + "assets/"
    cli = Path(os.environ.get("KSCRIPT_CLI", root / "target/debug/kscript")).resolve()
    with TemporaryDirectory() as temp:
        temp = Path(temp).resolve()
        overlay = temp / "files"
        for name in sorted(p.relative_to(root / "site/assets").as_posix() for p in (root / "site/assets/fonts").rglob("*") if p.is_file()) + list(THEME):
            source = checked_file(root, root / "site/assets" / name)
            target = overlay / "assets" / name
            target.parent.mkdir(parents=True, exist_ok=True)
            data = source.read_bytes()
            if version and name.endswith(".css"):
                data = data.replace(b"/assets/fonts/", (assets + "fonts/").encode())
            target.write_bytes(data)
        config = json.loads((root / "site/docs.json").read_text(encoding="utf-8"))
        config["files"] = "files"
        # Local paths are relative to the documentation root, /docs/ or /docs/X.Y.Z/.
        config["stylesheet"] = ["/assets/docs-base.css", "/assets/docs-theme.css", "/assets/native.css"]
        config["versions"] = "/versions.json"
        (temp / "docs.json").write_text(json.dumps(config), encoding="utf-8")
        out = temp / "out"
        env = dict(os.environ, KSCRIPT_HOME=str(temp / "home"))
        result = subprocess.run([cli, "docs", "--export", out, "--config", temp / "docs.json", "--env", "dev", "--json"],
                                cwd=temp, capture_output=True, text=True, timeout=120, env=env)
        if result.returncode:
            raise ValueError(f"kscript docs failed: {result.stdout} {result.stderr}")
        for path in sorted(out.rglob("*")):
            if path.is_symlink():
                raise ValueError(f"Unexpected link in the export: {path}")
            if not path.is_file():
                continue
            relative = path.relative_to(out).as_posix()
            url = docs + ("" if relative == "index.html" else relative.removesuffix("index.html"))
            files[url] = path.read_bytes()
    # Each tree has its own copy, so the picker works from any archived release.
    files[docs + "versions.json"] = json.dumps(
        {"latest": latest, "versions": [{"version": "latest", "url": "/docs/"}] + [{"version": v, "url": f"/docs/{v}/"} for v in versions]},
        separators=(",", ":")).encode()


def home_pages(root, files, releases=None):
    """The homepage, error page and the pages beside them, from the locked site graph.

    `releases` is the folder tools/site_releases.py wrote; without it the release pages say so.
    """
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        cli = stage(root, project)
        source, output = project / "input", project / "output"
        source.mkdir()
        output.mkdir()
        (source / ".keep").write_bytes(b"")
        # The homepage shows the text of these files.
        (source / "examples").mkdir()
        for path in sorted((root / "site/examples").glob("*.kscript")):
            shutil.copyfile(checked_file(root, path), source / "examples" / path.name)
        (source / "releases.txt").write_bytes(b"")
        (source / "earlier.txt").write_bytes(b"")
        if releases:
            for item in sorted(Path(releases).iterdir()):
                if item.is_file() and not item.is_symlink() and re.fullmatch(r"(releases|earlier|files-(cs-)?[0-9.]+|notes-(cs-)?[0-9.]+)\.(txt|md)", item.name):
                    (source / item.name).write_bytes(item.read_bytes())
            history = Path(releases) / "releases.json"
            if history.is_file() and not history.is_symlink():
                files["/assets/releases.json"] = history.read_bytes()
        result = subprocess.run(
            [cli, "run", "main.kscript", "--read", "input", "--write", "output", "--locked"],
            cwd=project, capture_output=True, text=True, timeout=90,
        )
        if result.returncode:
            raise ValueError(f"KScript site failed: {result.stdout} {result.stderr}")
        files["/"] = (output / "index.html").read_bytes()
        files["/404.html"] = (output / "404.html").read_bytes()
        for page in PAGES:
            files[f"/{page}/"] = (output / f"{page}.html").read_bytes()


def render(files, root, version=None, versions=(), releases=None):
    if not version:
        site_assets(root, files, "/assets/", None)
        for name in INSTALLERS:
            files["/" + name] = checked_file(root, root / name).read_bytes()
    newest = published(releases) or list(versions)
    docs_tree(root, files, version, versions, newest[0] if newest else "")
    if not version:
        home_pages(root, files, releases)


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids, self.urls = set(), set()

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id":
                if value in self.ids:
                    raise ValueError(f"Duplicate HTML id: {value}")
                self.ids.add(value)
            if key in ("href", "src", "data-index"):
                self.urls.add(value)


def validate(files):
    pages = {}
    for url, data in files.items():
        if url.endswith(".css"):
            for font in re.findall(r"url\((/[^)]+)\)", data.decode()):
                if font not in files:
                    raise ValueError(f"{url}: missing asset {font}")
        if url.endswith(("/", ".html")):
            pages[url] = Links()
            pages[url].feed(data.decode())
    for url, page in pages.items():
        for target in page.urls:
            parts = urlsplit(target)
            if parts.scheme in ("https", "http") and parts.hostname:
                continue
            if parts.scheme or parts.netloc:
                raise ValueError(f"{url}: broken link {target}")
            dest = urlsplit(urljoin(url, target)).path if parts.path else url
            if dest not in files or (
                    parts.fragment and (dest not in pages or unquote(parts.fragment) not in pages[dest].ids)):
                raise ValueError(f"{url}: broken link {target}")


def build(root=ROOT, version=None, versions=(), releases=None, release_files=None):
    if version and not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected a numeric X.Y.Z version")
    files = {}
    known = sorted({*versions, *([version] if version else [])}, key=lambda v: tuple(map(int, v.split("."))), reverse=True)
    render(files, root, versions=known, releases=releases)
    if version:
        render(files, root, version, known, releases=releases)
    if release_files:
        files.update(site_versions.pages(release_files))
    validate(files)
    return files


def earlier(files, releases=None):
    """The versions of previous /docs/versions.json files. A tag that is not a release drops out, if the list is there."""
    found = {item["version"] for file in files for item in json.loads(file.read_text(encoding="utf-8"))["versions"]
             if re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", item["version"])}
    if releases:
        found &= {line.split("|")[0] for line in (releases / "releases.txt").read_text(encoding="utf-8").splitlines()}
    return found


def write(files, target):
    # Only replace this tool's own generated directory, after all checks succeed.
    output = target / "site"
    if target.is_symlink() or output.is_symlink() or (output.exists() and not (output / "assets/search.json").is_file()):
        raise ValueError(f"Refusing to replace unmanaged output: {output}")
    target.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=target) as temp:
        staging = Path(temp) / "new"
        for url, data in files.items():
            path = staging / url[1:]
            if url.endswith("/"):
                path /= "index.html"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        # Keep the backup outside the disposable staging tree until the new
        # site is in place. Leave it intact if restoring the old site fails.
        backup = target / "site.previous"
        if backup.exists() or backup.is_symlink():
            raise ValueError(f"Recover the previous site before rebuilding: {backup}")
        had_site = output.exists()
        if had_site:
            output.rename(backup)
        try:
            staging.rename(output)
        except OSError:
            if had_site and not output.exists() and not output.is_symlink():
                backup.rename(output)
            raise
        if had_site:
            backup.rename(Path(temp) / "previous")
    print(f"Verified and wrote {len(files)} files to {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", help="Also stage a release snapshot at /docs/X.Y.Z/")
    parser.add_argument("--versions-file", type=Path, action="append", default=[], help="A previous /docs/versions.json, repeatable, to keep earlier releases in the picker")
    parser.add_argument("--releases", type=Path, help="The folder tools/site_releases.py wrote, for the releases and download pages")
    parser.add_argument("--release-files", type=Path, help="The folder tools/site_versions.py wrote, for the files editors read under /v/")
    parser.add_argument("--refresh-lock", action="store_true", help="Update the reviewed site graph before building")
    args = parser.parse_args()
    try:
        if args.refresh_lock:
            refresh_lock(ROOT)
        write(build(version=args.version, versions=earlier(args.versions_file, args.releases), releases=args.releases, release_files=args.release_files), ROOT / "target")
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
