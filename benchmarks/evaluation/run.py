"""Collect one step 12 record: processes, the issue application and the target matrix.

Reuses the peer, application and task tools. A part that fails or cannot run is
written to the report with its reason, never dropped. Local and offline: nothing
is downloaded or installed.
"""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess as sp
import sys
import tempfile
import time
import traceback

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks"))
sys.path.insert(0, str(ROOT / "benchmarks/application"))
import agent
import run as app

# The release platforms in .github/workflows/release.yml.
TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-unknown-linux-musl",
           "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc")


def output(command, **kwargs):
    return sp.check_output(command, text=True, stderr=sp.STDOUT, **kwargs).strip()


def fingerprint(path):
    return {"bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def environment(args):
    tools = {}
    for name, command in (("go", ["go", "version"]), ("php", ["php", "--version"]),
                          ("node", ["node", "--version"]), ("rustc", ["rustc", "--version"])):
        tools[name] = output(command).splitlines()[0] if shutil.which(command[0]) else "unavailable"
    cpu = memory = "unavailable"
    if platform.system() == "Darwin":
        cpu = output(["sysctl", "-n", "machdep.cpu.brand_string"])
        memory = int(output(["sysctl", "-n", "hw.memsize"]))
    return {"host": platform.platform(), "cpu": cpu, "cpus": os.cpu_count(), "memoryBytes": memory,
            "python": platform.python_version(), "tools": tools,
            "revision": output(["git", "rev-parse", "HEAD"], cwd=ROOT),
            "changedSources": output(["git", "status", "--porcelain", "--", "src", "Cargo.toml",
                                      "Cargo.lock", "libraries"], cwd=ROOT).splitlines(),
            "kscriptProduction": fingerprint(args.kscript_prod),
            "kscriptDeveloper": fingerprint(args.kscript_dev),
            "catalogue": fingerprint(args.catalogue)}


def processes(args, samples):
    engines = tuple(e for e in agent.peers.ENGINES if e != "php" or shutil.which("php"))
    with tempfile.TemporaryDirectory(prefix="kscript-eval-") as directory:
        results = agent.peers.benchmark(Path(directory), args.kscript_prod, samples, agent.FIXTURES,
                                        php=("php", "-n"), engines=engines)
    return {"engines": engines, "samples": samples, "workloads": results}


def rss(pid):
    return int(output(["ps", "-o", "rss=", "-p", str(pid)]))


def application(args, starts):
    """The issue report of benchmarks/application, without its Linux /proc reads."""
    names = ["after-app", "after-vm", "go"] + (["php"] if shutil.which("php") else [])
    app.COMMANDS = {name: app.COMMANDS[name] for name in names}
    # macOS has no VmHWM, so the peak field is dropped after summarising.
    app.rss = app.peak = rss
    saved = dict(os.environ)
    try:
        with tempfile.TemporaryDirectory(prefix="kscript-eval-") as directory:
            work = Path(directory)
            os.environ.update(GOPROXY="off", GOENV="off", GOTOOLCHAIN="local", KSCRIPT_ENV="prod",
                              KSCRIPT_HOME=str(work / "config"))
            for file in app.sources():
                shutil.copy(app.HERE / file, work)
            for name in ("issues", "client"):
                output([*app.GO_BUILD, "-o", name, name + ".go"], cwd=work)
            base = work / "after"
            base.mkdir()
            shutil.copy(args.kscript_dev, base / "kscript")
            shutil.copy(args.catalogue, base / "kscript-libraries-v1.json")
            env = dict(os.environ, KSCRIPT_CATALOG=str(base / "kscript-libraries-v1.json"))
            output(["./kscript", "make", "app", "--web", "app"], cwd=base, env=env)
            shutil.copy(work / "issues.kscript", base / "app")
            for command in (["lock", "issues.kscript"],
                            ["build", "issues.kscript", "--out", "../standalone", "--locked"]):
                output(["../kscript", *command], cwd=base / "app", env=env)
            runs, failures = [], []
            for index in range(starts):
                try:
                    runs.append(app.trial(work, index))
                except Exception as error:
                    failures.append({"trial": index, "error": repr(error)[:2000]})
            report = {"engines": names, "attemptedTrials": starts, "failedTrials": failures,
                      "requestsPerBatch": app.COUNT, "warmup": app.WARM, "rounds": app.ROUNDS,
                      "standalone": fingerprint(base / "standalone"),
                      "goBinary": fingerprint(work / "issues"), "runs": runs}
            if runs:
                app.STARTS = len(runs)
                report["results"] = app.summarize(runs)
                for case in report["results"].values():
                    for row in case.values():
                        del row["peakKiB"]
            return report
    finally:
        os.environ.clear()
        os.environ.update(saved)


def matrix(args, target_dir):
    installed = output(["rustup", "target", "list", "--installed"]).split()
    host = next(line.split()[1] for line in output(["rustc", "-vV"]).splitlines()
                if line.startswith("host:"))
    rows = []
    for target in TARGETS:
        row = {"target": target, "cliBuild": "not attempted", "cliRun": "not run",
               "standaloneBuild": "not attempted", "standaloneRun": "not run"}
        rows.append(row)
        if target not in installed:
            row["reason"] = "Rust target not installed (nothing is downloaded)"
            continue
        env = dict(os.environ, CARGO_TARGET_DIR=str(target_dir))
        if target.endswith("linux-musl") and target != host:
            env["CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER"] = "rust-lld"
        try:
            output(["cargo", "build", "--locked", "--release", "--no-default-features", "--bin",
                    "kscript", "--target", target], cwd=ROOT, env=env)
            cli = target_dir / target / "release/kscript"
            row.update(cliBuild="passed", cli=fingerprint(cli))
            if target == host:
                if output([cli, "run", ROOT / "benchmarks/evaluation/smoke.kscript"]):
                    row["cliRun"] = "passed"
            else:
                row["reason"] = "cross-built, no machine or emulator to run it here"
        except sp.CalledProcessError as error:
            row.update(cliBuild="failed", reason=error.output[-2000:])
            continue
        with tempfile.TemporaryDirectory(prefix="kscript-eval-") as directory:
            out = Path(directory) / "app"
            flags = [] if target == host else ["--target", target]
            try:
                output([args.kscript_prod, "build", ROOT / "benchmarks/evaluation/smoke.kscript",
                        "--out", out, *flags], env=env)
                row.update(standaloneBuild="passed", standaloneBytes=out.stat().st_size)
                if target == host:
                    result = output([out])
                    row["standaloneRun"] = "passed" if result == "42" else f"failed: {result[:200]}"
            except sp.CalledProcessError as error:
                row.update(standaloneBuild="failed", standaloneError=error.output[-2000:])
    return {"host": host, "targets": rows}


def markdown(report):
    env = report["environment"]
    lines = ["# Step 12 baseline: measured output", "",
             f"Baseline of revision `{env['revision'][:12]}`, not the final step 12 result. "
             "[Method and limitations](../../../benchmarks/evaluation/README.md). "
             "Generated by `benchmarks/evaluation/run.py` from [results.json](results.json).", "",
             f"Host: {env['cpu']}, {env['cpus']} CPUs, {env['host']}. Load average at start and end: "
             + " / ".join(", ".join(f"{x:.1f}" for x in report[k]) for k in ("startLoad", "endLoad"))
             + ". **The machine was busy with other work, so timings are noisy.**", "",
             "Tools: " + "; ".join(f"{k}: {v}" for k, v in env["tools"].items()) + "."]
    part = report["processes"]
    lines += ["", "## Processes (median / p95 ms)", ""]
    if "error" in part:
        lines.append("Failed: see results.json.")
    else:
        engines = part["engines"]
        lines += [f"{part['samples']} verified launches per cell.", "",
                  "| Workload | " + " | ".join(engines) + " |",
                  "| --- |" + " ---: |" * len(engines)]
        for name, case in part["workloads"].items():
            lines.append(f"| {name} | " + " | ".join(
                f"{case['process'][e]['median_ms']:.2f} / {case['process'][e]['p95_ms']:.2f}"
                for e in engines) + " |")
    part = report["application"]
    lines += ["", "## Issue application over loopback HTTP", ""]
    if "results" not in part:
        lines.append("Failed: see results.json.")
    else:
        lines += [f"{part['attemptedTrials']} trials, {len(part['failedTrials'])} failed. "
                  "`after-app` is the standalone build, `after-vm` the VM.", "",
                  "| Route-clients | Engine | req/s | median µs | p95 µs | p99 µs | RSS KiB |",
                  "| --- | --- | ---: | ---: | ---: | ---: | ---: |"]
        for case, engines in part["results"].items():
            for name, row in engines.items():
                lines.append(f"| {case} | {name} | {row['rps']} | {row['medianUs']:.0f} | "
                             f"{row['p95Us']:.0f} | {row['p99Us']:.0f} | {row['rssKiB']:.0f} |")
    part = report["matrix"]
    lines += ["", "## Architecture matrix", ""]
    if "error" in part:
        lines.append("Failed: see results.json.")
    else:
        lines += ["| Target | CLI build | CLI run | CLI bytes | App build | App run | Note |",
                  "| --- | --- | --- | ---: | --- | --- | --- |"]
        for r in part["targets"]:
            note = r.get("reason", "") if r["cliBuild"] != "failed" else "see results.json"
            if r["standaloneBuild"] == "failed":
                note += ("; app build refused, the CLI takes --target only on a Linux x64 host"
                         if "KS_USAGE" in r["standaloneError"] else "; app build failed, see results.json")
            size = r["cli"]["bytes"] if "cli" in r else ""
            lines.append(f"| {r['target']} | {r['cliBuild']} | {r['cliRun']} | {size} | "
                         f"{r['standaloneBuild']} | {r['standaloneRun']} | {note} |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript-prod", type=Path, required=True, help="release, --no-default-features")
    parser.add_argument("--kscript-dev", type=Path, required=True, help="release with host features")
    parser.add_argument("--catalogue", type=Path, required=True)
    parser.add_argument("--target-dir", type=Path, required=True, help="Cargo target for the matrix")
    parser.add_argument("--out", type=Path, required=True, help="new directory for the report")
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--starts", type=int, default=4)
    args = parser.parse_args()
    for name in ("kscript_prod", "kscript_dev", "catalogue", "target_dir", "out"):
        setattr(args, name, getattr(args, name).resolve())
    args.out.mkdir(parents=True)
    report = {"label": "baseline", "environment": environment(args),
              "settings": {"samples": args.samples, "starts": args.starts},
              "startUTC": time.strftime("%FT%TZ", time.gmtime()), "startLoad": os.getloadavg()}
    for name, part in (("processes", lambda: processes(args, args.samples)),
                       ("application", lambda: application(args, args.starts)),
                       ("matrix", lambda: matrix(args, args.target_dir))):
        print(name, flush=True)
        try:
            report[name] = part()
        except Exception as error:
            report[name] = {"error": traceback.format_exc()[-4000:],
                            "output": str(getattr(error, "output", ""))[-4000:]}
    report.update(endUTC=time.strftime("%FT%TZ", time.gmtime()), endLoad=os.getloadavg())
    # Keep machine paths out of published evidence.
    text = json.dumps(report, separators=(",", ":"))
    for folder, alias in ((args.target_dir, "$TARGET"), (ROOT, "$ROOT"), (Path.home(), "$HOME")):
        text = text.replace(str(folder), alias)
    (args.out / "results.json").write_text(text + "\n", encoding="utf-8")
    (args.out / "summary.md").write_text(markdown(report), encoding="utf-8")
    print(markdown(report))


if __name__ == "__main__":
    main()
