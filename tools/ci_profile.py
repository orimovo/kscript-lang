"""Build and transfer the native executables used by read-only package checks."""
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

INTEL = "x86_64-apple-darwin"
DARWIN = "aarch64-apple-darwin"
MUSL = "x86_64-unknown-linux-musl"
LIMIT = 128 * 1024 * 1024
# As the release builds the production command (docs/performance.md).
SMALLER = "-Cllvm-args=--inlinehint-threshold=50 -Cllvm-args=--inline-threshold=20"


def smaller():
    return {"RUSTFLAGS": f"{os.environ.get('RUSTFLAGS', '')} {SMALLER}".strip()}


def recipe(profile, system, arch, *, native_ci=True):
    if (system, arch) == ("macOS", "ARM64") and profile in ("intel-dev", "intel-minimal"):
        command, flags = recipe(profile.removeprefix("intel-"), "macOS", "X64", native_ci=native_ci)
        return command + ["--target", INTEL], flags
    if profile in ("macos-prod", "macos-dev") and (system, arch) == ("Linux", "X64"):
        command, flags = recipe("minimal" if profile == "macos-prod" else "dev", "macOS", "X64", native_ci=False)
        return command + ["--target", DARWIN], flags
    command = ["bash", "tools/debian12.sh"] if system == "Linux" else []
    command += ["cargo", "build", "--locked", "--release"]
    flags = {}
    if profile == "dev":
        command += ["--features", "host,mcp,fmt,lsp,debug,ide,fast-build", "--bins"]
        if arch == "X64" and system in ("Linux", "Windows"):
            flags = {"CARGO_PROFILE_RELEASE_LTO": "thin", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16"}
            # Leave room for the offline catalogue and installer in the 32 MiB download.
            if system == "Linux":
                flags["CARGO_PROFILE_RELEASE_OPT_LEVEL"] = "z"
                flags["CARGO_PROFILE_RELEASE_CODEGEN_UNITS"] = "4"
        elif native_ci and (system, arch) in (("Windows", "ARM64"), ("macOS", "X64")):
            # Package checks exercise all developer tools without size optimisation.
            flags = {"CARGO_PROFILE_RELEASE_LTO": "off", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "64",
                     "CARGO_PROFILE_RELEASE_OPT_LEVEL": "1"}
        elif system == "macOS" and arch == "X64":
            flags = {"CARGO_PROFILE_RELEASE_LTO": "off", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16"}
    elif profile == "minimal":
        command.append("--no-default-features")
        if arch == "ARM64" or system == "macOS":
            command += ["--bin", "kscript"]
    elif profile == "static" and (system, arch) == ("Linux", "X64"):
        # Two builds and a training run (tools/pgo.py), as the release does.
        command = command[:command.index("cargo")] + ["python3", "-B", "tools/pgo.py", "--target", MUSL]
        flags = smaller()
    else:
        raise ValueError("Unexpected CI profile")
    return command, flags


def identity(command, flags):
    settings = {k: v for k, v in os.environ.items() if k.startswith((
        "RUSTC", "RUSTFLAGS", "CARGO_PROFILE_", "CARGO_BUILD_", "CARGO_TARGET_", "CARGO_ENCODED_RUSTFLAGS",
        "KSCRIPT_FAST_TARGET", "KSCRIPT_CATALOG", "CC", "CFLAGS", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"))}
    if DARWIN in command:
        # macos_cross.py exports these after downloading the pinned linker.
        # Verify its build paths on save and derive them without downloads on restore.
        sdk = Path("target/macos-cross").resolve()
        settings.setdefault("SDKROOT", str(sdk))
        settings.setdefault("CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER", str(sdk / "macos-clang"))
        settings.setdefault("CC_aarch64_apple_darwin", str(sdk / "macos-clang"))
    # Scurry also checks the runner image, CPU, repository inputs and workflow,
    # including the pinned Debian image and catalogue digest.
    values = [str(Path.cwd()), command, flags, settings]
    if INTEL in command:
        values.append(subprocess.check_output(["xcodebuild", "-version"], text=True))
        values.append(subprocess.check_output(["xcrun", "--show-sdk-version"], text=True))
    for tool in ("rustc", "cargo"):
        values.append(subprocess.check_output([tool, "-vV"], text=True))
    return "ci-profile-" + hashlib.sha256(json.dumps(values, sort_keys=True).encode()).hexdigest()


def names(profile, system):
    ext = ".exe" if system == "Windows" else ""
    binaries = ("kscript", "kscript-fmt", "kscript-css") if profile in ("dev", "macos-dev", "intel-dev") else ("kscript",)
    return [name + ext for name in binaries]


def pack(path, folder, expected):
    with zipfile.ZipFile(path, "w") as archive:
        for name in expected:
            source = folder / name
            if source.is_symlink() or not source.is_file() or not 0 < source.stat().st_size <= LIMIT:
                raise ValueError("Invalid executable")
            archive.write(source, name)


def install(path, folder, expected):
    # Never extract archive paths. Validate the complete set before publishing
    # anything, including when the ARM job switches from production to dev.
    with zipfile.ZipFile(path) as archive, tempfile.TemporaryDirectory(dir=path.parent) as stage:
        if archive.namelist() != expected:
            raise ValueError("Unexpected binaries")
        for item in archive.infolist():
            if (not 0 < item.file_size <= LIMIT or item.compress_type != zipfile.ZIP_STORED
                    or stat.S_IFMT(item.external_attr >> 16) not in (0, stat.S_IFREG)):
                raise ValueError("Invalid executable")
            output = Path(stage) / item.filename
            output.write_bytes(archive.read(item))
            output.chmod(0o755)
        folder.mkdir(parents=True, exist_ok=True)
        for name in expected:
            (Path(stage) / name).replace(folder / name)


def main_key(profile, recipe_key):
    # The commit binds the workflow, lockfile, embedded docs, catalogue
    # pin and Debian image. The runner image pins the native SDKs.
    platform = [os.environ[k] for k in ("GITHUB_SHA", "RUNNER_OS", "RUNNER_ARCH", "ImageVersion")]
    if not all(platform):
        raise ValueError("Missing platform identity")
    sdk = {k: v for k, v in os.environ.items() if k.upper().startswith((
        "WINDOWSSDK", "VCTOOLS", "VCINSTALLDIR", "VSINSTALLDIR", "INCLUDE", "LIBPATH",
        "CXX", "LDFLAGS", "RUSTUP_TOOLCHAIN", "KSCRIPT_TEST_"))}
    inputs = json.dumps([platform, sdk, profile, recipe_key], sort_keys=True).encode()
    return f"ci-x64-{profile}-" + hashlib.sha256(inputs).hexdigest()


def receipt(path, key):
    with path.open("rb") as stream:
        return key + " " + hashlib.file_digest(stream, "sha256").hexdigest()


def store_main(cache, folder, expected, key):
    cache.mkdir()
    path = cache / "profile.zip"
    pack(path, folder, expected)
    (cache / "receipt").write_text(receipt(path, key), encoding="ascii")


def restore_main(cache, folder, expected, key):
    path, note = cache / "profile.zip", cache / "receipt"
    if (cache.is_symlink() or path.is_symlink() or note.is_symlink()
            or not path.is_file() or not note.is_file() or path.stat().st_size > MAX_SIZE
            or note.stat().st_size > 256 or note.read_text(encoding="ascii") != receipt(path, key)):
        raise ValueError("Invalid cached profile")
    install(path, folder, expected)


def arm_name(command, flags):
    # Include embedded docs, fixtures and catalogue pins as well as Cargo inputs.
    notes = {b"PROGRESS.md", b"SCRATCHPAD.md", b"SUGGESTIONS.md"}
    image = os.environ["ImageVersion"]
    if not image:
        raise ValueError("Missing image version")
    files = subprocess.check_output(["git", "ls-tree", "-rz", "HEAD"])
    key = hashlib.sha256(json.dumps([identity(command, flags), image]).encode())
    for entry in files.split(b"\0"):
        if not entry:
            continue
        path = entry.split(b"\t", 1)[1]
        if path in notes and entry.startswith(b"100644 blob "):
            continue
        if not path.startswith((b"site/locales/", b"progress/")):
            key.update(entry + b"\0")
    return "linux-arm64-dev-" + key.hexdigest()


def request(endpoint, *, stream=subprocess.PIPE):
    return subprocess.run(["gh", "api", "--hostname", "github.com", "--allow-escape-sequences",
                           f"repos/{os.environ['GITHUB_REPOSITORY']}/{endpoint}"],
                          stdout=stream, stderr=subprocess.DEVNULL, timeout=15, check=True).stdout


MAX_SIZE = 3 * LIMIT + 1024 * 1024  # Three executables and two zip containers


def arm_artifact(name, repo, get=request):
    page = json.loads(get(f"actions/artifacts?name={name}&per_page=10"))
    item = next(a for a in page["artifacts"] if a["name"] == name and not a["expired"]
                and a["workflow_run"]["head_branch"] == "main")
    source = item["workflow_run"]
    run = json.loads(get(f"actions/runs/{int(source['id'])}"))
    if not (source["repository_id"] == source["head_repository_id"] == repo
            and run["repository"]["id"] == run["head_repository"]["id"] == repo
            and run["id"] == source["id"] and run["head_sha"] == source["head_sha"]
            and run["path"] == ".github/workflows/ci.yml" and run["event"] == "push"
            and run["head_branch"] == "main" and run["status"] == "completed"
            and run["conclusion"] == "success" and 0 < item["size_in_bytes"] <= MAX_SIZE):
        raise ValueError("Untrusted ARM64 producer")
    # A tag named main is not proof that the source was accepted on main.
    revision = run["head_sha"]
    if (not re.fullmatch("[0-9a-f]{40}", revision)
            or json.loads(get(f"compare/{revision}...refs%2Fheads%2Fmain?per_page=1"))["merge_base_commit"]["sha"] != revision):
        raise ValueError("ARM64 producer outside main")
    # A producer outside the first page simply costs a local rebuild.
    jobs = json.loads(get(f"actions/runs/{run['id']}/attempts/{int(run['run_attempt'])}/jobs?per_page=100"))
    job, = [j for j in jobs["jobs"] if j["name"] == "package-arm64 / package-linux-arm64"]
    if not (job["run_id"] == run["id"]
            and job["run_attempt"] == run["run_attempt"] and job["head_sha"] == run["head_sha"]
            and job["conclusion"] == "success" and job["runner_group_id"] == 0
            and job["runner_group_name"] == "GitHub Actions"):
        raise ValueError("Unverified ARM64 job")
    log = get(f"actions/jobs/{int(job['id'])}/logs")
    receipt = f"Uploaded {name} artifact {int(item['id'])}".encode()
    if not re.search(rb"(?m)^\d{4}-\d{2}-\d{2}T[0-9:.]+Z " + re.escape(receipt) + rb"\r?$", log):
        raise ValueError("Missing ARM64 upload receipt")
    return item


def unpack_arm(path, item, folder):
    with path.open("rb") as stream:
        if (path.stat().st_size != item["size_in_bytes"]
                or "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest() != item["digest"]):
            raise ValueError("ARM64 archive digest mismatch")
    payload = path.with_name("preflight-dev.zip")
    with zipfile.ZipFile(path) as archive:
        entry, = archive.infolist()
        if entry.filename != payload.name or not 0 < entry.file_size <= MAX_SIZE:
            raise ValueError("Unexpected ARM64 archive member")
        with archive.open(entry) as src, payload.open("xb") as out:
            shutil.copyfileobj(src, out)
    install(payload, folder, names("dev", "Linux"))


def warm_arm(name, folder):
    try:
        item = arm_artifact(name, int(os.environ["GITHUB_REPOSITORY_ID"]))
        with tempfile.TemporaryDirectory(dir=folder.parent) as tmp:
            path = Path(tmp) / "archive.zip"
            with path.open("xb") as stream:
                request(f"actions/artifacts/{int(item['id'])}/zip", stream=stream)
            unpack_arm(path, item, folder)
    except (OSError, ValueError, KeyError, TypeError, StopIteration, subprocess.SubprocessError,
            zipfile.BadZipFile) as error:
        print(f"ARM64 host miss ({type(error).__name__}). Building locally.", file=sys.stderr)
    else:
        print("hit=true")


def main(mode, profile):
    system = os.environ["RUNNER_OS"]
    arch = os.environ["RUNNER_ARCH"]
    path = Path("target") / f"preflight-{profile}.zip"
    if mode == "install" and (system, arch) == ("macOS", "X64") and profile in ("intel-dev", "intel-minimal"):
        # The native verifier installs the cross-build into its normal release directory.
        return install(path, Path("target/release"), names(profile, system))
    command, flags = recipe(profile, system, arch, native_ci=mode != "build-full")
    target = command[command.index("--target") + 1] if "--target" in command else ""
    folder = Path("target") / target / "release"
    if mode in ("main-key", "main-save", "main-restore"):
        if system not in ("Windows", "Linux") or arch != "X64" or profile not in ("minimal", "dev"):
            raise ValueError("Unsupported main profile")
        cache = Path(os.environ["RUNNER_TEMP"]) / "ci-package"
        if mode == "main-key":
            if subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() != os.environ["GITHUB_SHA"]:
                raise ValueError("Different checkout")
            print("key=" + main_key(profile, identity(command, flags)))
        elif mode == "main-save":
            store_main(cache, folder, names(profile, system), os.environ["PROFILE_KEY"])
        else:
            restore_main(cache, folder, names(profile, system), os.environ["PROFILE_KEY"])
            print("hit=true")
    elif mode in ("warm", "seed"):
        if (system, arch, profile) != ("Linux", "ARM64", "dev"):
            raise ValueError("Expected Linux ARM64 developer build")
        name = arm_name(command, flags)
        if mode == "warm":
            return warm_arm(name, folder)
        pack(path, folder, names(profile, system))
        print("name=" + name)
    elif mode in ("build", "build-full"):
        if profile == "static":
            # llvm-profdata of the pinned toolchain, for tools/pgo.py.
            subprocess.run(["rustup", "component", "add", "llvm-tools"], check=True)
        subprocess.run(command, env=dict(os.environ, **flags), check=True)
    elif mode in ("save", "restore"):
        if mode == "save":
            pack(path, folder, names(profile, system))
        print("key=" + identity(command, flags))
    elif mode == "install":
        install(path, folder, names(profile, system))
    else:
        raise ValueError("Unexpected CI profile operation")


if __name__ == "__main__":
    main(*sys.argv[1:])
