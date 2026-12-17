"""Deploy the documentation image with the reviewed `kscript/docs-site` plan.

  python3 -B tools/docs_deploy.py plan --env staging
  python3 -B tools/docs_deploy.py run --env staging --executable target/bin/kscript-docs-deploy
  python3 -B tools/docs_deploy.py fetch --output target/bin
  python3 -B tools/docs_deploy.py refresh

The destination comes only from these variables, read when `run` starts:
KSCRIPT_DOCS_HOST, _USER, _FOLDER, _REGISTRY, _IMAGE and _DIGEST. A missing or
invalid one fails with a code before the command is started and before any
connection. Plans, locks and logs hold the names, never the values. The pinned
catalogue supplies `kscript/server` and `kscript/docs-site`. The committed
`site/deploy/` files lock their pins and the plan, so a changed package fails.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
DEPLOY = ROOT / "site/deploy"
PACKAGES = ("kscript-server", "kscript-docs-site")
NAMES = ["KSCRIPT_DOCS_DIGEST", "KSCRIPT_DOCS_FOLDER", "KSCRIPT_DOCS_HOST",
         "KSCRIPT_DOCS_IMAGE", "KSCRIPT_DOCS_REGISTRY", "KSCRIPT_DOCS_USER"]
LOCKS = ("kscript.json", "kscript.libs.lock", "kscript.command-deploy.lock")
EXECUTABLE = "providers/kscript-docs-site/deploy/kscript-docs-deploy"
SOURCE = "https://raw.githubusercontent.com/orimovo/kscript-libraries"


class Refused(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


def checked_environment(environ):
    """Every variable is present. Shape is checked again by the executable."""
    if not all(environ.get(name) for name in NAMES):
        raise Refused("KS_DOCS_ENV_MISSING")
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", environ["KSCRIPT_DOCS_DIGEST"]):
        raise Refused("KS_DOCS_ENV_INVALID")


def stage(root, project, files):
    """A project holding the site's environments, the locked pins and the catalogue's two packages."""
    shutil.copyfile(root / "site/environments.kscript", project / "environments.kscript")
    for name in LOCKS:
        source = root / "site/deploy" / name
        if not source.is_file() or source.is_symlink():
            raise Refused("KS_DOCS_LOCK_MISSING")
        shutil.copyfile(source, project / name)
    for package in PACKAGES:
        for name in ("kscript.json", "src/index.kscript"):
            path = project / "libraries" / package / name
            path.parent.mkdir(parents=True, exist_ok=True)
            # The original bytes, because the pins hash them.
            path.write_bytes(files[f"{package}/{name}"].encode("utf-8"))


def catalogue_files():
    path = os.environ.get("KSCRIPT_CATALOG")
    if not path:
        raise Refused("KS_DOCS_CATALOGUE_MISSING")
    return json.loads(Path(path).read_bytes())["files"]


def cli_path():
    return Path(os.environ.get("KSCRIPT_CLI", ROOT / "target/debug/kscript")).resolve()


def command(project, *args, environ=None):
    env = {k: v for k, v in (environ if environ is not None else os.environ).items()}
    env.update(KSCRIPT_ENV="ci", KSCRIPT_HOME=str(project / ".home"))
    return subprocess.run([cli_path(), *args], cwd=project, env=env, capture_output=True, timeout=600)


def plan(env, root=ROOT, run=command):
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        stage(root, project, catalogue_files())
        # Plans never receive the destination variables.
        done = run(project, "deploy", "--env", env, "--plan", environ={k: v for k, v in os.environ.items() if not k.startswith("KSCRIPT_DOCS_")})
        return done.returncode, done.stdout


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def execute(env, executable, root=ROOT, environ=None, run=command):
    environ = os.environ if environ is None else environ
    checked_environment(environ)
    expected = (root / "site/deploy/executable.sha256").read_text(encoding="utf-8").split()[0]
    path = Path(executable)
    if path.is_symlink() or not path.is_file() or path.name != "kscript-docs-deploy" or sha256(path) != expected:
        raise Refused("KS_DOCS_EXECUTABLE")
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        stage(root, project, catalogue_files())
        grants = [arg for name in NAMES for arg in ("--pass-env", name)]
        # The CLI sees only what it needs. It gives the executable the six names it was granted.
        needed = {k: v for k, v in environ.items() if k in NAMES or k in {"PATH", "KSCRIPT_CATALOG"}}
        done = run(project, "deploy", "--env", env, "--locked", "--exec", str(path.resolve()), *grants, environ=needed)
        return done.returncode, done.stdout


def preflight(environ):
    """Everything a deploy needs, checked before a build, a login or a push."""
    import docs_smoke
    checked_environment(environ)
    if not re.fullmatch(r"[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+", environ["KSCRIPT_DOCS_HOST"]) \
            or not re.fullmatch(r"[a-z][a-z0-9_-]{0,31}", environ["KSCRIPT_DOCS_USER"]) or environ["KSCRIPT_DOCS_USER"] == "root" \
            or not re.fullmatch(r"(/[a-z0-9_-]{1,63}){1,20}", environ["KSCRIPT_DOCS_FOLDER"]) \
            or not re.fullmatch(r"[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+", environ["KSCRIPT_DOCS_REGISTRY"]) \
            or not re.fullmatch(r"[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(/[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)*", environ["KSCRIPT_DOCS_IMAGE"]):
        raise Refused("KS_DOCS_ENV_INVALID")
    try:
        docs_smoke.base_from(environ)
    except docs_smoke.Failure as error:
        raise Refused(error.code)
    needed = ["SSH_KEY", "SSH_KNOWN_HOSTS"] + (["REGISTRY_USER", "REGISTRY_TOKEN"] if environ.get("NEED_REGISTRY") == "1" else [])
    if not all(environ.get(name) for name in needed):
        raise Refused("KS_DOCS_SECRET_MISSING")


def fetch(output, root=ROOT, opener=urllib.request.urlopen):
    tag = json.loads((root / "catalogue.json").read_text(encoding="utf-8"))["tag"]
    if not re.fullmatch(r"catalog/[0-9]+\.[0-9]+", tag):
        raise Refused("KS_DOCS_TAG")
    with opener(f"{SOURCE}/{tag}/{EXECUTABLE}", timeout=60) as response:
        if not response.geturl().startswith("https://"):
            raise Refused("KS_DOCS_FETCH")
        data = response.read(1024 * 1024 + 1)
    expected = (root / "site/deploy/executable.sha256").read_text(encoding="utf-8").split()[0]
    if len(data) > 1024 * 1024 or hashlib.sha256(data).hexdigest() != expected:
        raise Refused("KS_DOCS_EXECUTABLE")
    target = Path(output) / "kscript-docs-deploy"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    target.chmod(0o700)
    return target


def refresh(root=ROOT):
    """Pin the two packages and the plan, and the executable from a libraries checkout. Review the diff."""
    libraries = Path(os.environ["KSCRIPT_LIBRARIES_ROOT"]).resolve()
    files = catalogue_files()
    with TemporaryDirectory() as temp:
        project = Path(temp).resolve()
        shutil.copyfile(root / "site/environments.kscript", project / "environments.kscript")
        for package in PACKAGES:
            for name in ("kscript.json", "src/index.kscript"):
                path = project / "libraries" / package / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(files[f"{package}/{name}"].encode("utf-8"))
        for name in ("kscript/server", "kscript/docs-site"):
            done = command(project, "lib", "add", name)
            if done.returncode:
                raise Refused("KS_DOCS_REFRESH")
        done = command(project, "deploy", "--lock")
        if done.returncode:
            raise Refused("KS_DOCS_REFRESH")
        DEPLOY.mkdir(exist_ok=True)
        for name in LOCKS:
            shutil.copyfile(project / name, DEPLOY / name)
    digest = sha256(libraries / EXECUTABLE)
    (DEPLOY / "executable.sha256").write_text(f"{digest}  kscript-docs-deploy\n", encoding="utf-8")


def main(argv, environ=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    for name in ("plan", "run"):
        item = sub.add_parser(name)
        item.add_argument("--env", required=True, choices=("staging", "production"))
        if name == "run":
            item.add_argument("--executable", required=True)
    sub.add_parser("preflight")
    sub.add_parser("fetch").add_argument("--output", required=True)
    sub.add_parser("refresh")
    args = parser.parse_args(argv)
    try:
        if args.action == "plan":
            code, out = plan(args.env)
            sys.stdout.buffer.write(out)
            return code
        if args.action == "run":
            code, out = execute(args.env, args.executable, environ=environ)
            sys.stdout.buffer.write(out)
            return code
        if args.action == "preflight":
            preflight(environ if environ is not None else os.environ)
            return 0
        if args.action == "fetch":
            fetch(args.output)
            return 0
        refresh()
        return 0
    except Refused as error:
        print(json.dumps({"diagnostics": [{"code": error.code}], "schemaVersion": 1}), file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
