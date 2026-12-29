"""Reuse the last green standalone run's binaries only on an exact receipt."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import zipfile
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_profile as profile  # noqa: E402


def inputs(kind):
    system = os.environ["RUNNER_OS"]
    arch = os.environ["RUNNER_ARCH"]
    image = os.environ["ImageVersion"]
    if not image or not arch:
        raise ValueError("Missing image identity")
    if kind == "service":
        service = os.environ["SERVICE_KEY"]
        if not re.fullmatch("[a-f0-9]{64}", service):
            raise ValueError("Service is not isolated")
        sources = [service, "rust-1.95.0", "services"]
        paths = [".cargo", "rust-toolchain", "rust-toolchain.toml", ".github/workflows/library-service.yml", ".github/workflows/compatibility.yml",
                 "tools/service_inputs.py", "tools/compatibility_host.py", "tools/ci_profile.py"]
    else:
        # Include workflow, lockfiles, embedded documentation and every source.
        sources, paths = [], []
    tree = subprocess.check_output(["git", "ls-tree", "-rz", "HEAD", "--", *paths])
    if not tree:
        raise ValueError("Missing sources")
    settings = profile.identity([kind, system, arch, image, *sources], {})
    return hashlib.sha256(settings.encode() + tree).hexdigest()


def previous(repo, get):
    path = ".github/workflows/compatibility.yml"
    runs = json.loads(get("actions/workflows/compatibility.yml/runs?branch=main&status=success&per_page=10"))
    run = next(r for r in runs["workflow_runs"] if r["path"] == path and r["head_branch"] == "main"
               and r["event"] in ("schedule", "workflow_dispatch") and r["status"] == "completed"
               and r["conclusion"] == "success" and r["repository"]["id"] == r["head_repository"]["id"] == repo)
    sha = run["head_sha"]
    if (not re.fullmatch("[a-f0-9]{40}", sha)
            or json.loads(get(f"compare/{sha}...refs%2Fheads%2Fmain?per_page=1"))["merge_base_commit"]["sha"] != sha):
        raise ValueError("Producer outside main")
    return run


def artifact(run, job_name, name, key, get):
    rid, attempt = int(run["id"]), int(run["run_attempt"])
    jobs = json.loads(get(f"actions/runs/{rid}/attempts/{attempt}/jobs?per_page=100"))
    job, = [j for j in jobs["jobs"] if j["name"] == job_name]
    if not (job["run_id"] == rid and job["run_attempt"] == attempt and job["head_sha"] == run["head_sha"]
            and job["conclusion"] == "success" and job["runner_group_id"] == 0
            and job["runner_group_name"] == "GitHub Actions"):
        raise ValueError("Unverified producer")
    log = get(f"actions/jobs/{int(job['id'])}/logs")
    match, = re.finditer(rb"(?m)^\d{4}-\d\d-\d\dT[0-9:.]+Z Compatibility " + key.encode() + rb" artifact (\d+)\r?$", log)
    aid = int(match[1])
    item = json.loads(get(f"actions/artifacts/{aid}"))
    source = item["workflow_run"]
    if not (item["id"] == aid and item["name"] == name and not item["expired"]
            and 0 < item["size_in_bytes"] <= profile.MAX_SIZE and source["id"] == rid
            and source["head_sha"] == run["head_sha"] and source["head_branch"] == "main"
            and source["repository_id"] == source["head_repository_id"] == run["repository"]["id"]):
        raise ValueError("Unexpected artifact")
    return item


def unpack(path, item, folder, names):
    with path.open("rb") as stream:
        digest = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
        if path.stat().st_size != item["size_in_bytes"] or "sha256:" + digest.hexdigest() != item["digest"]:
            raise ValueError("Digest mismatch")
    with zipfile.ZipFile(path) as archive, tempfile.TemporaryDirectory(dir=path.parent) as temp:
        if sorted(archive.namelist()) != sorted(names):
            raise ValueError("Wrong set of executables")
        for entry in archive.infolist():
            if not (0 < entry.file_size <= profile.LIMIT and stat.S_IFMT(entry.external_attr >> 16) in (0, stat.S_IFREG)):
                raise ValueError("Invalid executable")
            dest = Path(temp) / entry.filename
            with archive.open(entry) as src, dest.open("xb") as out:
                shutil.copyfileobj(src, out)
            dest.chmod(0o755)
        folder.parent.mkdir(parents=True, exist_ok=True)
        Path(temp).rename(folder)


def restore(kind, key):
    run = previous(int(os.environ["GITHUB_REPOSITORY_ID"]), profile.request)
    system = os.environ["RUNNER_OS"]
    attempt = run["run_attempt"]
    if kind == "service":
        job, name = "library-service / build", f"library-service-{attempt}"
        folder, names = Path("target/native/release"), ["kscript-services"]
    else:
        job, name = ("ecosystem-host", f"ecosystem-host-{attempt}") if system == "Linux" else (
            f"platform-host ({os.environ['HOST_RUNNER']})", f"compatibility-host-{system}")
        folder, names = Path("target/release"), profile.names("dev", system)
    item = artifact(run, job, name, key, profile.request)
    with tempfile.TemporaryDirectory(dir=".") as tmp:
        path = Path(tmp) / "bundle.zip"
        with path.open("xb") as out:
            profile.request(f"actions/artifacts/{int(item['id'])}/zip", stream=out)
        unpack(path, item, folder, names)


if __name__ == "__main__":
    try:
        fingerprint = inputs(sys.argv[1])
        print("key=" + fingerprint)
        restore(sys.argv[1], fingerprint)
    except (OSError, ValueError, KeyError, TypeError, StopIteration, subprocess.SubprocessError,
            zipfile.BadZipFile, zlib.error, RuntimeError, EOFError) as error:
        print(f"Compatibility miss ({type(error).__name__}). Building locally.", file=sys.stderr)
    else:
        print("hit=true")
