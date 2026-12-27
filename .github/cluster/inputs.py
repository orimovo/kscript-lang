"""Only tracked sources, build outputs and local fixtures enter test containers."""
import json
import os
from pathlib import Path
import subprocess

root = Path.cwd()
files = subprocess.check_output(["git", "ls-files", "-z"]).decode().split("\0")[:-1]
files.extend("target/debug/" + name for name in ("kscript", "kscript-css", "kscript-fmt"))
files.extend(str(path) for path in Path("target").glob("kscript-*.*") if path.is_file())
paths = [str(root / file) for file in files]
for name in ("/usr/bin/dash", "/usr/bin/bash", "/usr/bin/env", "/usr/bin/true",
             "/usr/bin/false", "/usr/bin/cat", "/usr/bin/sleep", "/usr/bin/printf",
             "/usr/bin/echo", "/usr/bin/sort", "/usr/bin/wc", "/usr/bin/tr",
             "/usr/bin/head", "/usr/bin/tee", "/usr/bin/pwd", "/usr/bin/yes"):
    paths.append(name)
libraries = ["/lib/x86_64-linux-gnu/" + f for f in ("libm.so.6", "libtinfo.so.6")]
catalogue = os.environ["KSCRIPT_CATALOG"]
assert catalogue in paths
Path("cargo-maelstrom.toml").write_text(f"""
[[directives]]
network = "loopback"
working_directory = "{root}"
layers = [
    {{ stubs = [ "/{{proc,sys,tmp}}/", "/dev/{{full,null,random,urandom,zero}}", "{root}/target/tmp/" ] }},
    {{ paths = {json.dumps(paths)} }},
    {{ paths = {json.dumps(libraries)}, follow_symlinks = true }},
    {{ symlinks = [ {{ link = "/bin", target = "/usr/bin" }}, {{ link = "/usr/bin/sh", target = "/usr/bin/dash" }} ] }}
]
mounts = [
    {{ type = "tmp", mount_point = "/tmp" }},
    {{ type = "tmp", mount_point = "{root}/target/tmp" }},
    {{ type = "proc", mount_point = "/proc" }},
    {{ type = "sys", mount_point = "/sys" }},
    {{ type = "devices", devices = ["full", "null", "random", "urandom", "zero"] }}
]
[directives.added_environment]
HOME = "/tmp"
PATH = "/usr/bin:/bin"
KSCRIPT_TEST_NO_OPT = "1"
KSCRIPT_CATALOG = "{catalogue}"
KSCRIPT_REQUIRE_RELEASED_CATALOGUE = "1"
""")
