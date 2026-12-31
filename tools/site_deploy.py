"""Stage the built site with its environments, to plan or run `kscript deploy`.

`stage` writes a folder with site/deploy, site/nginx/nginx.conf, the built pages and kscript/server
from the verified catalogue. `--refresh-lock` selects kscript/server again and writes the manifest and the command
lock in site/deploy, to review with the change. A KSCRIPT_CLI with the publisher's key takes libraries from the store, so it is
filled first from the bundle beside the catalogue (`tools/catalogue.py fetch` puts it there); without one that
CLI stops with KS_LIBRARY_MISSING and changes nothing.

A cut stops (`--check-server`) when the catalogue has another kscript/server than the lock: a person reads each new
one. `--raise TAG`, with KSCRIPT_CATALOGUE_PUBLIC_KEY set, writes what that pull request holds: catalogue.json, the
manifest and lock in site/deploy and site/kscript.lock."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

from catalogue import BUNDLE
import docs_site
from docs_site import checked_file
import site_versions

ROOT = Path(__file__).resolve().parents[1]
INPUTS = ("environments.kscript",)
# What the site is served with. The image takes it as /etc/nginx/conf.d/default.conf.
NGINX = "site/nginx/nginx.conf"
# Written by the CLI: the exact package and everything the plan is made from.
PINNED = ("kscript.json", "kscript.command-deploy.lock")
PACKAGE = ("kscript.json", "src/index.kscript")
# The first kscript/server that builds an image, joins networks and mounts folders.
SERVER = (0, 3, 0)


def package(catalogue):
    """The files of kscript/server. The compiler checks them against the lock."""
    files = json.loads(Path(catalogue).read_bytes())["files"]
    version = json.loads(files["kscript-server/kscript.json"])["version"]
    if tuple(int(part) for part in version.split("-")[0].split(".")) < SERVER:
        raise ValueError(f"kscript/server {version} cannot deploy the site. Raise the pin in catalogue.json")
    return {name: files[f"kscript-server/{name}"] for name in PACKAGE}


def check_releases(pages, native):
    """The newest version in /v/index.json has its files, and /v/latest/ holds the same ones. A site
    without an index leaves the server's own in place, which `native` refuses."""
    index = pages / "v/index.json"
    if not index.is_file():
        if native:
            raise ValueError("The site has no native /v/index.json. The release needs its editor extension")
        return
    newest = json.loads(index.read_bytes())["latest"]
    if not site_versions.VERSION.fullmatch(newest):
        raise ValueError("Unexpected latest version in /v/index.json")
    sums, extension = ((pages / "v" / newest / name).read_bytes() for name in (site_versions.SUMS, site_versions.EXTENSION))
    for name, data in site_versions.release(sums, extension).items():
        for folder in (newest, "latest"):
            if (pages / "v" / folder / name).read_bytes() != data:
                raise ValueError(f"/v/{folder}/{name} is not the file of {newest}")


def stage(root, output, catalogue, pages, native=False):
    sources = package(catalogue)
    if not (pages / "index.html").is_file():
        raise ValueError("Build the site first with tools/docs_site.py")
    check_releases(pages, native)
    output.mkdir(parents=True)
    for name in INPUTS + PINNED:
        shutil.copyfile(checked_file(root, root / "site/deploy" / name), output / name)
    shutil.copyfile(checked_file(root, root / NGINX), output / "nginx.conf")
    for name, text in sources.items():
        path = output / "libraries/kscript-server" / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode("utf-8"))
    shutil.copytree(pages, output / "site", symlinks=True)
    return output


def check_server(root, catalogue):
    """Refuses a catalogue with another kscript/server than the one that was reviewed."""
    pin = json.loads((root / "site/deploy" / PINNED[0]).read_bytes())["dependencies"]["kscript/server"]["pin"]
    files = package(catalogue)
    found = [sha256(text.encode("utf-8")).hexdigest() for text in files.values()]
    if found == [pin["manifestSha256"], pin["sourceSha256"]]:
        return
    tag = json.loads((root / "catalogue.json").read_bytes())["tag"]
    version = json.loads(files[PACKAGE[0]])["version"]
    raise ValueError(
        f"{tag} has kscript/server {version}, and site/deploy locks {pin['version']}. A person reads each new "
        f"server first: run `python3 -B tools/site_deploy.py --raise {tag}`, open a pull request with what it "
        "wrote, have it reviewed, and cut again.")


def raise_pin(root, tag):
    """Everything that a pull request for a new catalogue holds."""
    def run(*command, **options):
        subprocess.run(command, cwd=root, check=True, **options)

    tool = str(root / "tools/catalogue.py")
    run(sys.executable, "-B", tool, "release", tag)
    run(sys.executable, "-B", tool, "fetch", "--output", "target")
    run("cargo", "build", "--locked", "--features", "ide", "--bin", "kscript")
    catalogue = root / "target/kscript-libraries-v1.json"
    cli = root / "target/debug" / ("kscript.exe" if os.name == "nt" else "kscript")
    refresh_lock(root, cli, catalogue)
    os.environ["KSCRIPT_CATALOG"] = str(catalogue)
    docs_site.refresh_lock(root)


def fill_store(cli, catalogue, env):
    """As the last step of an installation does. A CLI without a key takes nothing and says nothing."""
    bundle = Path(catalogue).with_name(BUNDLE)
    if bundle.is_file():
        subprocess.run([cli, "--fill-store"], env=dict(env, KSCRIPT_ENV="dev"), input=bundle.read_bytes(),
                       check=True, timeout=120)


def refresh_lock(root, cli, catalogue):
    package(catalogue)
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve() / "project"
        project.mkdir()
        env = dict(os.environ, KSCRIPT_CATALOG=str(catalogue), KSCRIPT_ENV="ci",
                   KSCRIPT_HOME=str(Path(temp).resolve() / "home"))
        fill_store(cli, catalogue, env)
        (project / PINNED[0]).write_text('{"schemaVersion":1,"dependencies":{}}', encoding="utf-8")
        subprocess.run([cli, "lib", "add", "kscript/server"], cwd=project, env=env, check=True, timeout=90)
        # The site keeps its libraries in folders, whatever form lib add wrote.
        subprocess.run([cli, "lib", "vendor"], cwd=project, env=env, check=True, timeout=90)
        for name in INPUTS:
            shutil.copyfile(checked_file(root, root / "site/deploy" / name), project / name)
        subprocess.run([cli, "deploy", "--lock"], cwd=project, env=env, check=True, timeout=90)
        for name in PINNED:
            shutil.copyfile(project / name, root / "site/deploy" / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/site-deploy")
    parser.add_argument("--pages", type=Path, default=ROOT / "target/site")
    parser.add_argument("--native", action="store_true", help="refuse a site whose latest release files are not native")
    parser.add_argument("--refresh-lock", action="store_true", help="a keyed KSCRIPT_CLI needs the bundle beside "
                        "the catalogue to fill its store")
    parser.add_argument("--check-server", action="store_true", help="refuse a kscript/server that the lock does not name")
    parser.add_argument("--raise", dest="tag", metavar="TAG", help="pin the catalogue of TAG and lock the site again")
    options = parser.parse_args()
    catalogue = os.environ.get("KSCRIPT_CATALOG", ROOT / "target/kscript-libraries-v1.json")
    if options.tag:
        raise_pin(ROOT, options.tag)
    elif options.check_server:
        try:
            check_server(ROOT, catalogue)
        except ValueError as error:
            sys.exit(f"::error::{error}")
    elif options.refresh_lock:
        cli = Path(os.environ.get("KSCRIPT_CLI", ROOT / "target/debug/kscript")).resolve()
        refresh_lock(ROOT, cli, catalogue)
    else:
        print(stage(ROOT, options.output.absolute(), catalogue, options.pages, options.native))
