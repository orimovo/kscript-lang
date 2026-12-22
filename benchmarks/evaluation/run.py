"""Collect one step 12 record: processes, the issue application and the target matrix.

Processes and the application repeat for --rounds, with the load recorded around
each, so one busy stretch cannot pass as the result.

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


def emulated(cli, image):
    """Run the smoke program in a local container. Never pulls and has no network."""
    with tempfile.TemporaryDirectory(prefix="kscript-eval-", dir=cli.parent) as directory:
        shutil.copy(cli, Path(directory) / "kscript")
        shutil.copy(ROOT / "benchmarks/evaluation/smoke.kscript", directory)
        # Only stdout is the result. Docker warns on stderr about an emulated platform.
        out = sp.check_output(["docker", "run", "--rm", "--pull=never", "--network", "none", "-v",
                               f"{directory}:/x:ro", "-w", "/x", image, "./kscript", "run", "smoke.kscript"],
                              text=True, timeout=120)
    if json.loads(out)["result"]["output"].strip() != "42":
        raise ValueError(out[-500:])
    return f"passed, emulated in {image}"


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
                if json.loads(output([cli, "run", ROOT / "benchmarks/evaluation/smoke.kscript"]))["result"]["output"].strip() == "42":
                    row["cliRun"] = "passed"
            elif args.docker_image and target == "x86_64-unknown-linux-musl":
                try:
                    row["cliRun"] = emulated(cli, args.docker_image)
                    row["reason"] = "cross-built; emulation is not a hardware result"
                except (sp.SubprocessError, OSError, ValueError, KeyError) as error:
                    row["cliRun"] = "failed, emulated"
                    row["reason"] = str(getattr(error, "output", error))[-2000:]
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


def loads(part):
    return " to ".join(f"{part[k][0]:.1f}" for k in ("startLoad", "endLoad"))


def markdown(report):
    env = report["environment"]
    rounds = report["rounds"]
    lines = [f"# Step 12 {report['label']}: measured output", "",
             f"Revision `{env['revision'][:12]}`. "
             "[Method and limitations](../../../benchmarks/evaluation/README.md). "
             "Generated by `benchmarks/evaluation/run.py` from [results.json](results.json).", "",
             f"Host: {env['cpu']}, {env['cpus']} CPUs, {env['host']}. **Not a dedicated machine.** "
             "One-minute load per round, start to end: "
             + "; ".join(f"round {n}: {loads(r)}" for n, r in enumerate(rounds, 1)) + ".", "",
             "Tools: " + "; ".join(f"{k}: {v}" for k, v in env["tools"].items()) + "."]
    failed = [f"round {n} {name}" for n, r in enumerate(rounds, 1) for name in ("processes", "application")
              if "error" in r[name]]
    failed += [f"round {n} application trial {f['trial']}" for n, r in enumerate(rounds, 1)
               for f in r["application"].get("failedTrials", [])]
    lines += ["", "Failed parts: " + (", ".join(failed) + ". See results.json." if failed else "none.")]

    good = [r["processes"] for r in rounds if "workloads" in r["processes"]]
    lines += ["", "## Processes", ""]
    if good:
        engines = good[0]["engines"]
        lines += [f"{good[0]['samples']} verified launches per cell per round. Each cell is the median of "
                  "every completed round in ms, then the highest p95.", "",
                  "| Workload | " + " | ".join(engines) + " |",
                  "| --- |" + " ---: |" * len(engines)]
        for name in good[0]["workloads"]:
            cells = []
            for engine in engines:
                rows = [part["workloads"][name]["process"][engine] for part in good]
                cells.append(" · ".join(f"{x['median_ms']:.2f}" for x in rows)
                             + f" (p95 ≤ {max(x['p95_ms'] for x in rows):.2f})")
            lines.append(f"| {name} | " + " | ".join(cells) + " |")

    good = [r["application"] for r in rounds if "results" in r["application"]]
    lines += ["", "## Issue report over loopback HTTP", ""]
    if good:
        lines += ["`after-app` is the standalone build, `after-vm` the VM. Median and p99 are microseconds, "
                  "one value per completed round. RSS is the largest median of any round.", "",
                  "| Route-clients | Engine | median µs | p99 µs | RSS KiB |", "| --- | --- | ---: | ---: | ---: |"]
        for case, engines in good[0]["results"].items():
            for name in engines:
                rows = [part["results"][case][name] for part in good]
                lines.append(f"| {case} | {name} | " + " · ".join(f"{x['medianUs']:.0f}" for x in rows)
                             + " | " + " · ".join(f"{x['p99Us']:.0f}" for x in rows)
                             + f" | {max(x['rssKiB'] for x in rows):.0f} |")

    part = report["matrix"]
    lines += ["", "## Architecture matrix on this host", ""]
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


def guarded(part):
    try:
        return part()
    except Exception as error:
        return {"error": traceback.format_exc()[-4000:], "output": str(getattr(error, "output", ""))[-4000:]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript-prod", type=Path, required=True, help="release, --no-default-features")
    parser.add_argument("--kscript-dev", type=Path, required=True, help="release with host features")
    parser.add_argument("--catalogue", type=Path, required=True)
    parser.add_argument("--target-dir", type=Path, required=True, help="Cargo target for the matrix")
    parser.add_argument("--out", type=Path, required=True, help="new directory for the report")
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--starts", type=int, default=4)
    parser.add_argument("--rounds", type=int, default=3, help="repeats of processes and application")
    parser.add_argument("--label", default="run")
    parser.add_argument("--docker-image", help="local image for an emulated Linux x64 CLI run")
    args = parser.parse_args()
    for name in ("kscript_prod", "kscript_dev", "catalogue", "target_dir", "out"):
        setattr(args, name, getattr(args, name).resolve())
    args.out.mkdir(parents=True)
    report = {"label": args.label, "environment": environment(args),
              "settings": {"samples": args.samples, "starts": args.starts, "rounds": args.rounds},
              "startUTC": time.strftime("%FT%TZ", time.gmtime()), "startLoad": os.getloadavg(), "rounds": []}
    for number in range(args.rounds):
        row = {"startLoad": os.getloadavg()}
        for name, part in (("processes", lambda: processes(args, args.samples)),
                           ("application", lambda: application(args, args.starts))):
            print(number + 1, name, flush=True)
            row[name] = guarded(part)
        row["endLoad"] = os.getloadavg()
        report["rounds"].append(row)
    print("matrix", flush=True)
    report["matrix"] = guarded(lambda: matrix(args, args.target_dir))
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
