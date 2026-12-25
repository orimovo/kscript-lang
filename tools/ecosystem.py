"""Ecosystem check: run the tests and examples of kscript-libraries against this compiler.

Compiler changes have repeatedly broken libraries without notice. This runs the
libraries' own lists, tools/test_packages.sh and tools/test_services.sh, so a check
that they gain runs here too. On its own each list stops at the first failure. Here
`python3` is a function of the list's shell, which keeps every result and goes on, so
one run names each broken package or example with the failing check and the first
diagnostic code. It never installs packages, fetches code or widens any grant.

Each check is named when it starts, and again with its time when it ends. With
`--part` a run does only its own checks, so that CI can run the parts side by side.

    python3 -B tools/ecosystem.py run --libraries DIR --kscript BIN --output DIR [--part NAME]
"""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

PASS, FAIL, SKIP = "pass", "fail", "skip"
TIMEOUT, MISSING, UNSTABLE = "timeout", "missing", "passed when it was repeated"
# A stopgap: tests/worker_deaths.py alone takes 540 to 630 seconds. Back to 600
# when the libraries have made it shorter.
SECONDS = 900
# The long checks of the services list. `--part rest` runs what no other part
# names, so that a new check is never left out.
PARTS = {
    "deaths": ("tests/worker_deaths.py",),
    "queues": ("tests/queue_insight.py", "tests/queue_ops.py", "tests/schedule.py",
               "tests/shared_state.py", "tests/worker_command.py", "tests/workers.py"),
}
REST = "rest"
# Some library tests race with programs that they kill. So a failed check runs once
# more, but only until this many have failed: a change that breaks much is not unstable.
REPEATS = 3
# The last lines of a failed check, for the log of the run.
SHOWN = 40
CODE = re.compile(r'"code"\s*:\s*"([A-Za-z0-9_.-]+)"|\b(KS_[A-Z0-9_]+)\b')
PACKAGE = re.compile(r"(?:libraries|providers)/kscript-([a-z0-9-]+)/")
EXAMPLE = re.compile(r"examples/([^/]+)/")

PACKAGES, SERVICES = "tools/test_packages.sh", "tools/test_services.sh"
# Bash reads the file that BASH_ENV names before a script. The shells that the
# checks start must not read it.
SHELL = """unset BASH_ENV
python3() { "$ECOSYSTEM_PYTHON" -B "$ECOSYSTEM_TOOL" check "$@"; }
python() { python3 "$@"; }
"""


def first_code(text):
    """The earliest diagnostic code in the output, or None."""
    match = CODE.search(text or "")
    return (match.group(1) or match.group(2)) if match else None


def describe(path):
    """Name the package or example a script belongs to: (subject, kind)."""
    if match := PACKAGE.search(path):
        return f"kscript-{match.group(1)}", "package"
    if match := EXAMPLE.search(path):
        return f"examples/{match.group(1)}", "example"
    return Path(path).with_suffix("").as_posix(), "test"


def result(subject, kind, check, status, code=None, detail=None, seconds=0.0):
    return {"subject": subject, "kind": kind, "check": check, "status": status,
            "code": code, "detail": detail, "seconds": round(seconds, 1)}


def part_of(args):
    """The part that runs a check. Its script can come after that of a program that starts it."""
    return next((name for name, scripts in PARTS.items() if set(scripts) & set(args)), REST)


def library_results(stdout, exit_code, check="kscript test libraries"):
    """Fold the JSON from `kscript test libraries` into one result per package and kind."""
    try:
        cases = json.loads(stdout)["result"]["cases"]
    except (ValueError, KeyError, TypeError):
        status = PASS if exit_code == 0 else FAIL
        return [result("libraries", "package", check, status, first_code(stdout),
                       None if status == PASS else f"exit {exit_code}")]
    groups = {}
    for case in cases:
        subject = describe(case.get("file", ""))[0]
        label = "examples" if str(case.get("name", "")).startswith("example:") else "unit tests"
        groups.setdefault((subject, label), []).append(case)
    found = []
    for (subject, label), members in sorted(groups.items()):
        failed = [c for c in members if not c.get("passed")]
        first = failed[0] if failed else None
        diagnostic = (first or {}).get("diagnostic") or {}
        found.append(result(
            subject, "package", f"{check}: {label}", FAIL if failed else PASS,
            diagnostic.get("code") or first_code(json.dumps(first)) if first else None,
            first["name"] if first else None))
    if exit_code != 0 and not any(r["status"] == FAIL for r in found):
        found.append(result("libraries", "package", check, FAIL, None, f"exit {exit_code}"))
    return found


def stop(running):
    """End a check and all that it started, so that none of it runs beside the next one."""
    if hasattr(os, "killpg"):
        os.killpg(running.pid, signal.SIGKILL)
    else:
        running.kill()


def check(args, output, seconds=SECONDS):
    """What `python3 ARGS` does in a list. A failed check is kept and does not end the list."""
    if args[:1] != ["-B"] or not args[1:2] or not args[1].endswith(".py"):
        return subprocess.run([sys.executable, *args]).returncode
    path = args[1]
    part = os.environ.get("ECOSYSTEM_PART")
    # What the list builds with its own tools, every part needs.
    if part and not path.startswith("tools/") and part_of(args) != part:
        return 0
    # Without the paths that differ from one machine to the next.
    name = " ".join([path, *(a for a in args[2:] if not os.path.isabs(a))])
    log = output / "logs" / (re.sub(r"[^\w.-]+", "_", name) + ".log")
    kept = output / "results.jsonl"
    earlier = [json.loads(line) for line in kept.read_text(encoding="utf-8").splitlines()] if kept.exists() else []
    def say(*words):
        with open(output / "progress.txt", "a", encoding="utf-8") as progress:
            print(*words, sep="  ", file=progress)

    say("start", name)
    started = time.monotonic()
    # A file and not a pipe: a program that a check leaves behind holds a pipe open.
    with open(log, "wb") as file:
        def once():
            # A group of its own: a test is often a program of the one started here.
            with subprocess.Popen([sys.executable, *args], stdout=file, stderr=file, start_new_session=True) as running:
                try:
                    code = running.wait(timeout=seconds)
                    return f"exit {code}" if code else None
                except BaseException as stopped:
                    stop(running)
                    if isinstance(stopped, subprocess.TimeoutExpired):
                        return TIMEOUT
                    raise
        status, detail = PASS, once()
        if detail:
            if detail == TIMEOUT or len(broken(earlier)) >= REPEATS:
                status = FAIL
            else:
                say("again", f"{time.monotonic() - started:.0f} s", name)
                status = FAIL if once() else PASS
    found = first_code(log.read_text(encoding="utf-8", errors="replace")) if detail else None
    if status == PASS and detail:
        detail = UNSTABLE
    row = result(*describe(path), name, status, found, detail, time.monotonic() - started)
    with open(kept, "a", encoding="utf-8") as file:
        file.write(json.dumps({**row, "log": log.name}) + "\n")
    say(row["status"], f"{row['seconds']:.0f} s", name)
    return 0


def follow(process, progress):
    """Print what the checks say as they say it, until the list ends."""
    with open(progress, encoding="utf-8") as heard:
        while True:
            try:
                process.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                pass
            while line := heard.readline():
                print(line, end="", flush=True)
            if process.returncode is not None:
                return process.returncode


def run_list(path, args, libraries, output, part=None):
    """Every result of one of the libraries' lists."""
    kept, log = output / "results.jsonl", output / "logs" / (path.replace("/", "_") + ".log")
    kept.unlink(missing_ok=True)
    progress = output / "progress.txt"
    progress.write_text("", encoding="utf-8")
    printed = log.with_suffix(".json")
    print(f"start  {path}", flush=True)
    started = time.monotonic()
    with tempfile.TemporaryDirectory() as folder, open(printed, "wb") as out, open(log, "wb") as errors:
        shell = Path(folder) / "shell.sh"
        shell.write_text(SHELL, encoding="utf-8", newline="\n")
        system = {"Darwin": "macOS"}.get(platform.system(), platform.system())
        env = {"RUNNER_OS": system, **os.environ, "PYTHONUTF8": "1", "BASH_ENV": shell.as_posix(),
               "ECOSYSTEM_PYTHON": sys.executable, "ECOSYSTEM_TOOL": str(Path(__file__).resolve()),
               "ECOSYSTEM_OUTPUT": str(output), "ECOSYSTEM_PART": part or "",
               # The log of a check that is stopped has what it had printed.
               "PYTHONUNBUFFERED": "1"}
        # On Windows a bare `bash` is the one of WSL, whatever PATH says.
        process = subprocess.Popen([shutil.which("bash") or "bash", path, *args], cwd=libraries, env=env,
                                   stdin=subprocess.DEVNULL, stdout=out, stderr=errors)
        code = follow(process, progress)
    print(f"ended  {time.monotonic() - started:.0f} s  {path}", flush=True)
    printed, said = (file.read_text(encoding="utf-8", errors="replace") for file in (printed, log))
    rows = [json.loads(line) for line in kept.read_text(encoding="utf-8").splitlines()] if kept.exists() else []
    # Only the last command of the packages list, `kscript test libraries`, prints this.
    if '"cases"' in printed:
        return rows + [{**row, "log": log.with_suffix(".json").name} for row in library_results(printed, code)]
    # A list that ends early, or runs nothing, leaves checks out.
    if code or not rows:
        rows.append({**result(path, "test", path, FAIL, first_code(printed + said), f"exit {code}"), "log": log.name})
    return rows


def run_all(libraries, kscript, output, service=None, part=None):
    results = []
    # The packages list adds the .exe itself. It is short, and one part has all of it.
    if part in (None, REST):
        results = run_list(PACKAGES, [str(kscript).removesuffix(".exe")], libraries, output)
    if service:
        return results + run_list(SERVICES, [str(kscript), str(service)], libraries, output, part)
    return [*results, result(SERVICES, "test", SERVICES, SKIP, detail=MISSING)]


def broken(results):
    return [r for r in results if r["status"] == FAIL]


def unstable(results):
    return [r for r in results if r["detail"] == UNSTABLE]


def counts(results):
    return {status: sum(r["status"] == status for r in results) for status in (PASS, FAIL, SKIP)}


def markdown(results, meta):
    """A Markdown report: the broken items first, then a one-line tally."""
    tally = counts(results)
    lines = ["## Ecosystem check", "",
             f"kscript-lang `{meta.get('compiler', '?')}` against kscript-libraries "
             f"`{meta.get('libraries', '?')}` on {meta.get('platform', '?')}.", "",
             f"**{tally[FAIL]} broken**, {tally[PASS]} passed, {tally[SKIP]} skipped.", ""]
    rows = broken(results)
    if rows:
        lines += ["| Package or example | Check | Result | First code | Failure |", "|---|---|---|---|---|"]
        for r in rows:
            lines.append("| {} | `{}` | {} | {} | {} |".format(
                cell(r["subject"]), cell(r["check"]), r["status"],
                f"`{cell(r['code'])}`" if r["code"] else "none", cell(r["detail"] or "")))
        lines.append("")
    for r in unstable(results):
        lines += [f"Unstable: {cell(r['subject'])} (`{cell(r['check'])}`) failed once and {UNSTABLE}.", ""]
    skipped = [r for r in results if r["status"] == SKIP]
    if skipped:
        lines += ["", "<details><summary>Skipped</summary>", ""]
        lines += [f"- {cell(r['subject'])} (`{cell(r['check'])}`)" for r in skipped]
        lines += ["", "</details>"]
    return "\n".join(lines) + "\n"


def cell(value):
    return str(value or "").replace("|", "\\|").replace("\n", " ")[:200]


def annotations(results):
    """One GitHub error per broken package or example, and a warning per unstable one."""
    return [f"::{level} title=Library tests::{name}"
            for level, rows in (("error", broken(results)), ("warning", unstable(results)))
            for name in sorted({r["subject"] for r in rows})]


def git_revision(folder):
    try:
        return subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=folder, text=True,
                              capture_output=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ["check"]:
        return check(argv[1:], Path(os.environ["ECOSYSTEM_OUTPUT"]))
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    run = sub.add_parser("run")
    run.add_argument("--libraries", type=Path, required=True)
    run.add_argument("--kscript", type=Path, required=True)
    run.add_argument("--output", type=Path, required=True)
    run.add_argument("--catalog", type=Path, default=os.environ.get("KSCRIPT_CATALOG"))
    run.add_argument("--service", type=Path, help="The native service. Without it the service checks are left out")
    run.add_argument("--part", choices=[REST, *PARTS], help="Run only the checks of this part. Without it, all")
    args = parser.parse_args(argv)

    if args.part not in (None, REST) and not args.service:
        parser.error(f"--part {args.part} needs --service")
    if not args.catalog:
        parser.error("--catalog or KSCRIPT_CATALOG is needed")
    os.environ["KSCRIPT_CATALOG"] = str(args.catalog.resolve())
    libraries, output = args.libraries.resolve(), args.output.resolve()
    shutil.rmtree(output, ignore_errors=True)
    (output / "logs").mkdir(parents=True)
    results = run_all(libraries, args.kscript.resolve(), output, args.service and args.service.resolve(), args.part)
    meta = {"compiler": git_revision(Path(__file__).resolve().parents[1]), "libraries": git_revision(libraries),
            "platform": platform.system()}
    (output / "ecosystem.json").write_text(
        json.dumps({"meta": meta, "counts": counts(results), "results": results}, indent=2) + "\n", encoding="utf-8")
    report = markdown(results, meta)
    (output / "ecosystem.md").write_text(report, encoding="utf-8")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(report)
    # ci-ok refuses a run without it: a job that did nothing also counts as a success.
    if found := os.environ.get("GITHUB_OUTPUT"):
        with open(found, "a", encoding="utf-8") as handle:
            handle.write(f"passed={counts(results)[PASS]}\n")
    for name in sorted({row["log"] for row in broken(results)}):
        text = (output / "logs" / name).read_text(encoding="utf-8", errors="replace")
        print(f"\n--- {name}", *text.splitlines()[-SHOWN:], sep="\n")
    print(report)
    if os.environ.get("GITHUB_ACTIONS"):
        print(*annotations(results), sep="\n")
    return 1 if broken(results) else 0


if __name__ == "__main__":
    sys.exit(main())
