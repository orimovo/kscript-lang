"""Keep downloaded .debs only. APT owns dependency resolution and installation."""
import hashlib
import os
import platform
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import unquote

ARCHIVES = Path("/var/cache/apt/archives")


def restore(cache, name, metadata):
    # The runner's signed indexes determine the package, version and digest.
    # Never use a filename, checksum or package index supplied by the cache.
    path = cache / name
    if not path.is_file() or path.is_symlink():
        return
    data = path.read_bytes()
    if "SHA256: " + hashlib.sha256(data).hexdigest() not in metadata.splitlines():
        print(f"Discarding invalid {name}")
        return
    # Pass the bytes we checked, never a user-writable path, to root.
    subprocess.run(["sudo", "tee", str(ARCHIVES / name)], input=data,
                   stdout=subprocess.DEVNULL, check=True)


def download(package, cache, *, refreshed=False, options=()):
    args = ["apt-get", *options, "install", "--download-only", "--no-install-recommends", "-y", package]
    plan = subprocess.check_output([*args, "--print-uris"], text=True)
    names = re.findall(r"^'[^']+' ([a-z0-9+.-]+_[^/\s_]+_[a-z0-9-]+\.deb) ", plan, re.M)
    # An updated download alongside an old image index often means the
    # mirror removed the planned version. A cache can only prompt a refresh.
    if not refreshed:
        for name in names:
            if not (cache / name).is_file() and any(cache.glob(name.split("_")[0] + "_*.deb")):
                raise OSError("Refresh the signed package indexes before downloading")
    for name in names:
        if (cache / name).is_file():
            pkg, version, arch = unquote(name[:-4]).split("_")
            spec = pkg if arch == "all" else f"{pkg}:{arch}"
            metadata = subprocess.check_output(["apt-cache", *options, "show", f"{spec}={version}"], text=True)
            restore(cache, name, metadata)
    try:
        subprocess.run(["sudo", *args], check=True)
    except subprocess.CalledProcessError:
        # A dependency can disappear after APT has fetched the requested
        # package. The refreshed plan then omits that completed download.
        # Leave stale dependency versions out of the cache.
        save(cache, [name for name in names if name.startswith(package + "_")])
        raise
    save(cache, names)


def save(cache, names):
    cache.mkdir(exist_ok=True)
    for name in names:
        source = ARCHIVES / name
        if source.is_file() and not (cache / name).exists():
            with (cache / name).open("xb") as copy:
                copy.write(source.read_bytes())


def noble_x64():
    return (platform.machine() == "x86_64" and platform.system() == "Linux"
            and platform.freedesktop_os_release().get("VERSION_CODENAME") == "noble")


def direct_install(package, cache):
    # Hosted images may point at a slow mirror list. Use only the pockets
    # both packages need and keep the runner's original sources and lists intact.
    path = subprocess.check_output(["sudo", "mktemp", "/run/ci-apt-XXXXXXXX.list"], text=True).strip()
    try:
        sources = "".join(
            f"deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] "
            f"https://{host}.ubuntu.com/ubuntu {suite} main universe\n"
            for host, suite in (("archive", "noble"), ("archive", "noble-updates"),
                                ("security", "noble-security"))
        )
        subprocess.run(["sudo", "tee", path], input=sources, text=True, stdout=subprocess.DEVNULL, check=True)
        subprocess.run(["sudo", "chmod", "644", path], check=True)
        options = ["-o", f"Dir::Etc::sourcelist={path}", "-o", "Dir::Etc::sourceparts=-"]
        try:
            subprocess.run(["sudo", "apt-get", *options, "-o", "Acquire::Languages=none",
                            "-o", "Acquire::IndexTargets::deb::DEP-11::DefaultEnabled=false",
                            "-o", "Acquire::IndexTargets::deb::CNF::DefaultEnabled=false",
                            "-o", "Acquire::https::Timeout=8", "--no-list-cleanup",
                            "--error-on=any", "update", "-qq"], check=True)
            download(package, cache, refreshed=True, options=options)
        except (OSError, subprocess.CalledProcessError):
            print("Direct Ubuntu fetch unavailable. Retrying with runner mirrors.")
            return False
        subprocess.run(["sudo", "apt-get", *options, "install", "-y",
                        "--no-install-recommends", package], check=True)
        return True
    finally:
        subprocess.run(["sudo", "unlink", path], check=True)


def install(package):
    if package not in ("valgrind", "redis-server", "wget2", "busybox"):
        raise ValueError("Unexpected CI dependency")
    cache = Path(os.environ["RUNNER_TEMP"]) / ("apt-" + package)
    try:
        # Prefer the authenticated indexes shipped with the hosted image.
        download(package, cache)
    except (OSError, subprocess.CalledProcessError):
        if noble_x64() and direct_install(package, cache):
            return
        # Missing or stale indexes. Only refresh Ubuntu on hosted Noble.
        sources = Path("/etc/apt/sources.list.d/ubuntu.sources")
        options = ["-o", f"Dir::Etc::sourcelist={sources}", "-o", "Dir::Etc::sourceparts=-"] if sources.is_file() else []
        subprocess.run(["sudo", "apt-get", *options, "-o", "Acquire::Languages=none", "update", "-qq"], check=True)
        try:
            download(package, cache, refreshed=True)
        except (OSError, subprocess.CalledProcessError):
            print("Download cache unavailable. Installing directly with APT.")
    subprocess.run(["sudo", "apt-get", "install", "-y", "--no-install-recommends", package], check=True)


if __name__ == "__main__":
    install(sys.argv[1])
