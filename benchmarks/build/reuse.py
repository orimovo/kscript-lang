"""Compare normal builds with reusing one Rust runtime archive for the typed fixture."""
import hashlib
import json
import time

from run import CHECKS, FLAGS, digest, execute, main, measure, rustc, summary, time_processes, toolchains, write_edit

ENGINES = ("go", "kscript", "linked")
LIB_FLAGS = ["--edition=2024", "--crate-name", "kscript_runtime", "--crate-type=rlib"]


def split(source):
    # Only the trusted, non-host typed fixture. Keep crate attributes on both
    # sides and leave the generated state, rules, functions and main together.
    marker = b"use execute as dispatch;\n"
    if source.count(marker) != 1:
        raise ValueError("Expected one non-host dispatch marker")
    runtime, body = source.split(marker)
    header = runtime[:runtime.index(b"pub mod domain {")]
    # The standalone entry point calls these two crate-private GC APIs.
    runtime = runtime.replace(b"pub(crate) struct Stats", b"pub struct Stats")
    runtime = runtime.replace(b"pub(crate) fn measure<", b"pub fn measure<")
    runtime = runtime.replace(b"\nmod cycle {", b"\npub mod cycle {")
    return runtime, header + b"use kscript_runtime::*;\n" + marker + body


def probe(cli, tmp):
    versions = toolchains(cli)
    archive = tmp / "libkscript_runtime.rlib"
    builds = {k: [] for k in (*ENGINES, "emit_rust", "app_rustc")}
    timings = {k: [] for k in ENGINES}
    sizes = {k: [] for k in (*ENGINES, "emit_rust", "app_source")}
    checksums = []
    script = tmp / "main.kscript"
    for edit in range(6):
        expected = write_edit(tmp, edit)
        folder = tmp / str(edit)
        folder.mkdir()
        start = edit % len(ENGINES)
        order = ENGINES[start:] + ENGINES[:start]
        for engine in order:
            dest = folder / engine
            if engine == "go":
                elapsed = execute(["go", "build", "-o", dest, tmp / "main.go"])[0]
            elif engine == "kscript":
                elapsed = execute([cli, "build", script, "--out", dest])[0]
            else:
                begin = time.perf_counter_ns()
                emitted, payload = execute([cli, "emit-rust", script])
                source = json.loads(payload)["result"]["source"].encode()
                runtime, app = split(source)
                if not edit:
                    original = runtime
                    setup = rustc(runtime, ["-O"], archive, flags=LIB_FLAGS)
                    archive_hash = digest(archive)
                elif runtime != original or digest(archive) != archive_hash:
                    raise ValueError("Runtime source or archive changed between edits")
                compiled = rustc(app, ["-O", "--extern", f"kscript_runtime={archive}"], dest)
                elapsed = time.perf_counter_ns() - begin
                if edit:
                    builds["emit_rust"].append(emitted)
                    builds["app_rustc"].append(compiled)
                    sizes["emit_rust"].append(len(source))
                    sizes["app_source"].append(len(app))
            measure([dest], engine, expected)
            if edit:
                builds[engine].append(elapsed)
                sizes[engine].append(dest.stat().st_size)
        if edit:
            checksums.append(expected)
            time_processes(folder, order, expected, timings)

    if toolchains(cli) != versions:
        raise ValueError("Compiler or input changed during measurement")
    metadata = {
        **versions,
        "rotation": ENGINES,
        "runtime_flags": [*LIB_FLAGS, "-O", *CHECKS],
        "app_flags": [*FLAGS, "-O", "--extern", "kscript_runtime=$TMP/libkscript_runtime.rlib", *CHECKS],
        "scope": "One warmup, five edits. Linked includes emit_rust, split, verification and app_rustc. "
                 "app_rustc includes linking. Process samples include startup, stdout and exit.",
    }
    return {
        "metadata": metadata, "expected_by_edit": checksums, "artifact_bytes": sizes,
        "runtime_setup": {"rustc_ns": setup, "source_bytes": len(original),
                          "source_sha256": hashlib.sha256(original).hexdigest(),
                          "archive_bytes": archive.stat().st_size, "archive_sha256": archive_hash},
        "build": {k: summary(v) for k, v in builds.items()},
        "process": {k: summary(v) for k, v in timings.items()},
    }


if __name__ == "__main__":
    main(probe, __doc__)
