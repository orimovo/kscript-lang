"""Research probe for linking checked typed programs to a precompiled VM on Linux x64.

This uses only disassembly emitted by the selected compiler for the fixed peer
workload. No file input for external programs or unverified instruction tables.
"""
import json
from pathlib import Path
import re
import subprocess
import time

from run import ROOT, SOURCES, digest, execute, main, measure, summary, toolchains

TARGET = "x86_64-unknown-linux-musl"
FLAGS = ["rustc", "--edition=2024", "--target", TARGET, "-O", "-C", "overflow-checks=yes",
         "-C", "strip=symbols", "-C", "linker=rust-lld"]
# Rotate different expressions and change the opcode sequence on every edit.
TOTAL = 501475000
CASES = (("total", TOTAL), ("total * 2", TOTAL * 2), ("total + 5", TOTAL + 5),
         ("total - 4", TOTAL - 4), ("total % 97", TOTAL % 97), ("total * 3 + 4", TOTAL * 3 + 4))


def quote(text):
    # Always generate a Rust string literal, even for quotes or line breaks.
    return '"' + "".join("\\u{" + format(ord(c), "x") + "}" for c in text) + '"'


def number(n):
    if type(n) is not int:
        raise ValueError("Expected integer operand")
    return str(n)


def option(n):
    return "None" if n is None else "Some(" + number(n) + ")"


def operand(value):
    if not re.fullmatch(r"[A-Z][a-zA-Z]*(?:\((?:-?[0-9]+|true|false)(?:, (?:-?[0-9]+|true|false))*\))?", value):
        raise ValueError("Unsupported instruction")
    return "Op::" + value


def array(items):
    return "&[" + ",".join(items) + "]"


def source(data):
    rules = []
    for t in data["types"]:
        if t["kind"] != "type" or t["base"] not in ("int", "handle"):
            raise ValueError("Only the typed fixture is supported")
        numbers = array(number(x) for x in t["not"] if type(x) is int)
        strings = array(quote(x) for x in t["not"] if type(x) is str)
        rules.append("RuleData{base:" + quote(t["base"]) + ",min:" + option(t["min"])
                     + ",max:" + option(t["max"]) + ",numbers:" + numbers + ",text:" + strings
                     + ",variants:&[],fields:&[]}")
    bodies = array("(" + number(b["locals"]) + "," +
                   array(operand(i["op"]) for i in b["instructions"]) + ")" for b in data["bodies"])
    args = [bodies, array(quote(x) for x in data["strings"]),
            array(array(number(x) for x in slots) for slots in data["layouts"]), array(rules)]
    return ("#![forbid(unsafe_code)]\nuse ks_image::{Op,RuleData};fn main(){ks_image::start(" +
            ",".join(args) + ");}").encode()


def compile_unit(code, flags, output):
    subprocess.run([*FLAGS, *flags, "-", "-o", output], cwd=ROOT / "src", input=code,
                   timeout=120, check=True)


def probe(cli, tmp):
    metadata = toolchains(cli)
    lib = tmp / "libks_image.rlib"
    runtime = Path(__file__).with_suffix(".rs")
    start = time.perf_counter_ns()
    compile_unit(runtime.read_bytes(), ["--crate-name", "ks_image", "--crate-type=rlib"], lib)
    archive_hash = digest(lib)
    setup = time.perf_counter_ns() - start
    engines = ("go", "embedded_vm")
    builds, timings = ({k: [] for k in engines} for _ in range(2))
    sizes, first = {k: [] for k in engines}, {}
    for i, (expression, result) in enumerate(CASES):
        dest = tmp / str(i)
        dest.mkdir()
        for path, before in zip(SOURCES, ("fmt.Println(total)", "echo total")):
            text = path.read_text(encoding="utf-8")
            if text.count(before) != 1:
                raise ValueError("Expected one output expression")
            text = text.replace(before, before.replace("total", expression))
            (tmp / path.name).write_text(text, encoding="utf-8")
        for name in engines[::1 if i % 2 == 0 else -1]:
            binary = dest / name
            if name == "go":
                elapsed = execute(["go", "build", "-o", binary, tmp / "main.go"])[0]
            else:
                start = time.perf_counter_ns()
                doc = json.loads(execute([cli, "bytecode", tmp / "main.kscript"])[1])
                code = source(doc["result"])
                if digest(lib) != archive_hash:
                    raise ValueError("Runtime changed")
                compile_unit(code, ["--crate-name", "app", "--extern", "ks_image=" + str(lib)], binary)
                elapsed = time.perf_counter_ns() - start
            measure([binary], name, str(result))
            if not i:
                first[name] = elapsed
            else:
                builds[name].append(elapsed)
                sizes[name].append(binary.stat().st_size)
        if i:
            for r in range(6):
                for name in engines[::1 if r % 2 == 0 else -1]:
                    timings[name].append(measure([dest / name], name, str(result)))
    if metadata != toolchains(cli):
        raise ValueError("Compiler or fixtures changed")
    return {"metadata": {**metadata, "runtime_sha256": digest(runtime), "flags": FLAGS,
                         "scope": "Research probe only. Linked KScript VM vs Go. "
                                  "First app after separate runtime build, then five expression edits."},
            "runtime_build_ns": setup, "first_ns": first, "cases": CASES, "app_bytes": sizes,
            "build": {k: summary(v) for k, v in builds.items()},
            "process": {k: summary(v) for k, v in timings.items()}}


if __name__ == "__main__":
    main(probe, __doc__)
