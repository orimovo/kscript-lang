"""Assemble only runner toolchain files, tracked sources and verified assets."""
import json
import os
from pathlib import Path
import re
import subprocess

def read(*args):
    return subprocess.check_output(args, text=True).strip()

root = Path.cwd()
sysroot = Path(read("rustc", "--print", "sysroot"))
gcc = Path(read("gcc", "-print-libgcc-file-name")).parent
lib = Path("/usr/lib/x86_64-linux-gnu")
py = Path("/usr/bin/python3").resolve()
target = root / "target"
catalogue = Path(os.environ["KSCRIPT_CATALOG"])
assert catalogue == target / "kscript-libraries-v1.json" and catalogue.is_file()
fixtures = target / "lookup"
fixtures.mkdir(exist_ok=True)
(fixtures / "hosts").write_text("127.0.0.1 localhost\n")
(fixtures / "nsswitch.conf").write_text("hosts: files\n")
added = set()
def add(file):
    file = Path(file)
    name = os.path.normpath(file)
    if name in added or not file.is_file():
        return
    added.add(name)

def binary(file):
    add(file)
    result = subprocess.run(["ldd", str(file)], text=True, capture_output=True)
    for dep in re.findall(r"(?:=> |^\s*)(/\S+) \(", result.stdout, re.M):
        if not dep.endswith(("ld-linux-x86-64.so.2", "libc.so.6", "libgcc_s.so.1")):
            add(dep)

for cmd in ("dash bash env true false cat sleep printf echo sort wc tr head tee pwd yes "
            "ls stat cp touch mkfifo mkdir rm chmod cut sed grep awk dirname basename "
            "readlink mktemp date id uname tail mv ln dd timeout od sha256sum find "
            "kill xargs seq expr which cmp as ld cc gcc").split():
    path = Path("/usr/bin") / cmd
    if path.is_file():
        binary(path)
binary(py)
add("/usr/bin/python3")
for f in (Path("/usr/lib") / py.name).rglob("*"):
    if "__pycache__" not in f.parts:
        if f.suffix == ".so":
            binary(f)
        else:
            add(f)
for f in (sysroot / "lib").glob("*.so*"):
    binary(f)
binary(sysroot / "bin/rustc")
for triple in ("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl"):
    for f in (sysroot / "lib/rustlib" / triple).rglob("*"):
        if f.name in ("rust-lld", "ld.lld"):
            binary(f)
        elif f.suffix in (".a", ".rlib", ".rmeta", ".o", ".so"):
            add(f)
for f in gcc.iterdir():
    if f.name in ("collect2", "liblto_plugin.so"):
        binary(f)
    elif f.name in ("libgcc.a", "libgcc_eh.a", "libgcc_s.so", "libatomic.so") or f.suffix == ".o":
        add(f)
for glob in ("*crt*.o","libc.*","libc_nonshared.a","libm.*","libmvec.*",
             "libdl.*","libpthread.*","libutil.*","librt.*","libresolv.*","libgcc_s.*"):
    for f in lib.glob(glob):
        add(f)
# The GNU linker scripts name absolute paths under /lib. Preserve both
# spellings from the runner without replacing the sandbox's loader directory.
for f in tuple(added):
    if Path(f).parent == lib:
        add(Path("/lib/x86_64-linux-gnu") / Path(f).name)
for script in ("libm.so", "libc.so"):
    for name in re.findall(rb"/(?:usr/)?lib(?:64)?/[a-zA-Z0-9_./+-]+", (lib / script).read_bytes()):
        path = Path(os.fsdecode(name))
        if path.name.startswith(("libm", "libc", "ld-linux")):
            if not path.is_file():
                raise FileNotFoundError(path)
            add(path)
required = "/lib/x86_64-linux-gnu/libmvec.so.1"
if required not in added:
    raise RuntimeError(f"missing native linker input: {required}")
unique = {Path(p).resolve() for p in added}
print("Tool paths", len(added), "unique files", len(unique),
      "bytes", sum(p.stat().st_size for p in unique))

files = read("git", "ls-files", "-z").strip("\0").split("\0")
files.extend("target/debug/" + name for name in ("kscript", "kscript-css", "kscript-fmt"))
files.extend(str(path) for path in target.glob("kscript-*.*") if path.is_file())
paths = [str(root / file) for file in files]
Path("cargo-maelstrom.toml").write_text(f"""
[[directives]]
network = "loopback"
working_directory = "{root}"
layers = [
    {{ stubs = [ "/{{proc,sys,tmp}}/", "/dev/{{full,null,random,urandom,zero}}", "{target}/tmp/" ] }},
    {{ paths = {json.dumps(paths)} }},
    {{ paths = {json.dumps(sorted(added))}, follow_symlinks = true }},
    {{ paths = ["{fixtures}/hosts", "{fixtures}/nsswitch.conf"], strip_prefix = "{fixtures}", prepend_prefix = "/etc" }},
    {{ symlinks = [ {{ link = "/bin", target = "/usr/bin" }}, {{ link = "/usr/bin/sh", target = "/usr/bin/dash" }} ] }}
]
mounts = [
    {{ type = "tmp", mount_point = "/tmp" }},
    {{ type = "tmp", mount_point = "{target}/tmp" }},
    {{ type = "proc", mount_point = "/proc" }},
    {{ type = "sys", mount_point = "/sys" }},
    {{ type = "devices", devices = ["full", "null", "random", "urandom", "zero"] }}
]
[directives.added_environment]
HOME = "/tmp"
PATH = "{sysroot}/bin:/usr/bin:/bin"
LIBRARY_PATH = "{gcc}:/usr/lib/x86_64-linux-gnu"
KSCRIPT_TEST_NO_OPT = "1"
KSCRIPT_CATALOG = "{catalogue}"
KSCRIPT_REQUIRE_RELEASED_CATALOGUE = "1"
""")
