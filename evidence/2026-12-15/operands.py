"""Time integer-only edits of the typed fixture with a cached checked application."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "benchmarks/build"))
from run import (
    CHECKS, FLAGS, ROOT, digest, execute, main, measure, summary, time_processes, toolchains, write_edit,
)
from reuse import LIB_FLAGS, split

ENGINES = ("go", "stub_0", "stub_O", "app_O")
APP_FLAGS = ["--edition=2024", "--crate-name", "app", "--crate-type=rlib"]
OPT = {"stub_0": ["-C", "opt-level=0"], "stub_O": ["-O"], "app_O": ["-O"]}

# Exact lines emitted for this fixture only. Thread the integer operands from
# the entry point to f0 without changing checks, instruction order or locations.
CALLS = {
    b"fn execute(slots: usize) -> Execution {":
        b"fn execute(slots: usize, operands: &[i64; 7]) -> Execution {",
    b"    f0(&mut state, 0).map_err(|code| (code, state.location))?;":
        b"    f0(&mut state, 0, operands).map_err(|code| (code, state.location))?;",
    b"fn launch(slots: usize) {":
        b"fn launch(slots: usize, operands: &[i64; 7]) {",
    b"        let (result, stats) = gc::measure(|| dispatch(slots));":
        b"        let (result, stats) = gc::measure(|| dispatch(slots, operands));",
    b"        dispatch(slots)":
        b"        dispatch(slots, operands)",
    b"fn f0(s:&mut State,base:usize)->Result<(),String>{ let mut block=0usize;":
        b"fn f0(s:&mut State,base:usize,operands:&[i64;7])->Result<(),String>{ let mut block=0usize;",
    b"fn main() {  launch(13); }":
        b"pub fn start(operands: &[i64; 7]) { launch(13, operands); }",
}


def partition(app, edit):
    """Accept exactly the six integer loads and one scalar offset from this benchmark."""
    if not 0 <= edit <= 5:
        raise ValueError("Unexpected edit")
    remaining = CALLS.copy()
    lines = app.split(b"\n")
    for i, line in enumerate(lines):
        if line in CALLS:
            if line not in remaining:
                raise ValueError(f"Duplicate generated line {line!r}")
            lines[i] = remaining.pop(line)
    if remaining:
        raise ValueError(f"Missing generated lines {list(remaining)}")

    # Match complete load instructions, never portions of quoted program data.
    values = []
    for i, line in enumerate(lines):
        if match := re.fullmatch(rb"\{let value=Val::Int\((\d+)\); s.stack.push\(value\);\}", line):
            if len(values) == 4:
                raise ValueError("Missing scalar offset")
            lines[i] = b"{let value=Val::Int(operands[%d]); s.stack.push(value);}" % len(values)
            values.append(match[1])
        elif match := re.fullmatch(rb"let t1=Some\((\d+)i64\);", line):
            if len(values) != 4:
                raise ValueError("Unexpected offset location")
            lines[i] = b"let t1=Some(operands[4]);"
            values.append(match[1])
    if values != [b"0", b"0", b"10000", b"4", str(edit + 1).encode(), b"0", b"10"]:
        raise ValueError(f"Unexpected operands for edit {edit}: {values}")
    stub = b"#![forbid(unsafe_code)]\nfn main() { app::start(&[" + b",".join(values) + b"]); }\n"
    return b"\n".join(lines), stub


def compile_rust(source, flags, dest):
    # Drain both pipes during the short link to avoid wait() polling delays.
    start = time.perf_counter_ns()
    result = subprocess.run(["rustc", *flags, *CHECKS, "-", "-o", dest], input=source,
                            capture_output=True, cwd=ROOT, timeout=120)
    elapsed = time.perf_counter_ns() - start
    if result.returncode:
        raise ValueError(result.stderr.decode())
    return elapsed


def emit(cli, script):
    elapsed, payload = execute([cli, "emit-rust", script])
    runtime, app = split(json.loads(payload)["result"]["source"].encode())
    return elapsed, runtime, app


def archive(source, flags, dest):
    elapsed = compile_rust(source, flags, dest)
    return {"rustc_ns": elapsed, "source_sha256": hashlib.sha256(source).hexdigest(),
            "archive_bytes": dest.stat().st_size, "archive_sha256": digest(dest)}


def probe(cli, tmp):
    versions = toolchains(cli)
    script = tmp / "main.kscript"
    lib = tmp / "libkscript_runtime.rlib"
    code = tmp / "libapp.rlib"
    runtime_link = ["--extern", f"kscript_runtime={lib}"]
    app_link = ["--extern", f"app={code}", "-L", f"dependency={tmp}"]
    write_edit(tmp, 0)
    _, runtime, app = emit(cli, script)
    body, _ = partition(app, 0)
    runtime_setup = archive(runtime, [*LIB_FLAGS, "-O"], lib)
    app_setup = archive(body, [*APP_FLAGS, "-O", *runtime_link], code)

    builds = {e: [] for e in ENGINES}
    timings = {e: [] for e in ENGINES}
    sizes = {e: [] for e in ENGINES}
    frontend = {e: [] for e in OPT}
    backend = {e: [] for e in OPT}
    checksums = []
    for edit in range(6):
        expected = write_edit(tmp, edit)
        folder = tmp / str(edit)
        folder.mkdir()
        index = edit % len(ENGINES)
        order = ENGINES[index:] + ENGINES[:index]
        for engine in order:
            dest = folder / engine
            if engine == "go":
                elapsed = execute(["go", "build", "-o", dest, tmp / "main.go"])[0]
            else:
                start = time.perf_counter_ns()
                emitted, current, source = emit(cli, script)
                if current != runtime or digest(lib) != runtime_setup["archive_sha256"]:
                    raise ValueError("Runtime or its archive changed")
                link = runtime_link
                if engine != "app_O":
                    candidate, source = partition(source, edit)
                    if candidate != body or digest(code) != app_setup["archive_sha256"]:
                        raise ValueError("Application body or its archive changed")
                    link = app_link
                compiled = compile_rust(source, [*FLAGS, *OPT[engine], *link], dest)
                elapsed = time.perf_counter_ns() - start
                if edit:
                    frontend[engine].append(emitted)
                    backend[engine].append(compiled)
            measure([dest], engine, expected)
            if edit:
                builds[engine].append(elapsed)
                sizes[engine].append(dest.stat().st_size)
        if edit:
            checksums.append(expected)
            time_processes(folder, order, expected, timings)

    if toolchains(cli) != versions:
        raise ValueError("Compiler or input changed during measurement")
    runtime_flags = ["--extern", "kscript_runtime=$TMP/libkscript_runtime.rlib"]
    stub_flags = ["--extern", "app=$TMP/libapp.rlib", "-L", "dependency=$TMP"]
    metadata = {
        **versions,
        "rotation": ENGINES,
        "runtime_flags": [*LIB_FLAGS, "-O", *CHECKS],
        "app_library_flags": [*APP_FLAGS, "-O", *runtime_flags, *CHECKS],
        "executable_flags": {
            e: [*FLAGS, *opts, *(runtime_flags if e == "app_O" else stub_flags), *CHECKS]
            for e, opts in OPT.items()
        },
        "scope": "Five integer-only edits after warmup. app_O rebuilds the application. "
                 "stub_0 and stub_O reuse the checked application and rebuild the operand table entry point. "
                 "Build includes CLI emission, JSON, archive verification, compilation and linking.",
    }
    return {
        "metadata": metadata, "expected_by_edit": checksums, "artifact_bytes": sizes,
        "runtime_setup": runtime_setup, "app_setup": app_setup,
        "build": {k: summary(v) for k, v in builds.items()},
        "emit_rust": {k: summary(v) for k, v in frontend.items()},
        "app_rustc": {k: summary(v) for k, v in backend.items()},
        "process": {k: summary(v) for k, v in timings.items()},
    }


if __name__ == "__main__":
    main(probe, __doc__)
