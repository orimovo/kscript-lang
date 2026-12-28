#!/usr/bin/env python3
"""Prepare a pinned linker so Linux x64 can build the Apple Silicon binaries.

Rust compiles for macOS anywhere, but linking needs Apple's linker and library
stubs. Zig supplies a Mach-O linker, which also adds the ad-hoc signature, and
the libSystem stub. No Apple SDK is involved. The macOS job runs the result.
"""
import argparse
import hashlib
import io
import os
import pathlib
import platform
import sys
import urllib.request
import zipfile

TARGET = "aarch64-apple-darwin"
# Rust's own default for this target. Zig's default is newer.
ZIG_TARGET = "aarch64-macos.11.0-none"
URL = (
    "https://files.pythonhosted.org/packages/db/81/f9f5c7fd68d80b8edff2a641a1c95ac4125356387d298374227040b8e1e8/"
    "ziglang-0.15.2-py3-none-manylinux_2_12_x86_64.manylinux2010_x86_64.musllinux_1_1_x86_64.whl"
)
SHA256 = "806316453d1ede7174ed3fefb8e5348154629089c3bb5fe812dfd0e172fac130"

# Dependencies name these libraries but call nothing in them, so the stubs
# export nothing: a call added later fails the link instead of the program.
STUBS = {
    "lib/libiconv.tbd": "/usr/lib/libiconv.2.dylib",
    "lib/libobjc.tbd": "/usr/lib/libobjc.A.dylib",
    "Foundation.framework/Foundation.tbd": "/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation",
}
STUB = """--- !tapi-tbd
tbd-version: 4
targets: [ arm64-macos ]
install-name: '{}'
...
"""

# rustc passes these for Apple's linker. Zig takes its own -target instead.
LINKER = """#!/usr/bin/env python3
import os
import pathlib
import sys

root = pathlib.Path(__file__).resolve().parent
kept, args = [], iter(sys.argv[1:])
for arg in args:
    if arg in ("-arch", "-target", "-isysroot"):
        next(args, None)
    elif not arg.startswith(("-mmacosx-version-min", "--target=")):
        kept.append(arg)
zig = str(root / "ziglang/zig")
os.execv(zig, [zig, "cc", "-target", "{target}", f"-L{{root}}/lib", f"-F{{root}}", *kept])
"""


# C dependencies (ring, for TLS) need a compiler and an archiver for the target.
ARCHIVER = """#!/usr/bin/env python3
import os
import pathlib
import sys

zig = str(pathlib.Path(__file__).resolve().parent / "ziglang/zig")
os.execv(zig, [zig, "ar", *sys.argv[1:]])
"""


def write(root):
    """Write the library stubs, the archiver and the linker; return the linker's path."""
    for name, install_name in STUBS.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(STUB.format(install_name), encoding="utf-8")
    linker = root / "macos-clang"  # rustc reads the argument style from the name
    linker.write_text(LINKER.format(target=ZIG_TARGET), encoding="utf-8")
    linker.chmod(0o755)
    archiver = root / "macos-ar"
    archiver.write_text(ARCHIVER, encoding="utf-8")
    archiver.chmod(0o755)
    return linker


def unpack(data, root):
    if hashlib.sha256(data).hexdigest() != SHA256:
        raise ValueError("The Zig archive does not match its pinned digest")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        archive.extractall(root, [n for n in archive.namelist() if n.startswith("ziglang/")])
    (root / "ziglang/zig").chmod(0o755)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=pathlib.Path, default=pathlib.Path("target/macos-cross"))
    parser.add_argument("--env", type=pathlib.Path, help="Append the build's variables here, such as $GITHUB_ENV")
    args = parser.parse_args()
    if (platform.system(), platform.machine()) != ("Linux", "x86_64"):
        parser.error("The pinned linker runs on Linux x64 only")
    root = args.output.resolve()
    root.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(URL, timeout=120) as response:
        unpack(response.read(), root)
    # SDKROOT only stops rustc looking for Xcode: the linker drops it.
    linker = write(root)
    name = TARGET.replace("-", "_")
    lines = (
        f"CARGO_TARGET_{name.upper()}_LINKER={linker}\n"
        f"CC_{name}={linker}\nAR_{name}={root / 'macos-ar'}\nSDKROOT={root}\n"
    )
    if args.env:
        with args.env.open("a", encoding="utf-8") as env:
            env.write(lines)
    print(lines, end="")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"Cannot prepare the macOS linker: {error}")
