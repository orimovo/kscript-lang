"""Ecosystem check: run the tests and examples of kscript-libraries against this compiler.

Compiler changes have repeatedly broken libraries without notice. This runs the
libraries' own lists, tools/test_packages.sh and tools/test_services.sh, so a check
that they gain runs here too. On its own each list stops at the first failure. Here
`python3` is a function of the list's shell, which keeps every result and goes on, so
one run names each broken package or example with the failing check and the first
diagnostic code. It never installs packages, fetches code or widens any grant.

Each check is named when it starts, and again with its time when it ends, and the
run ends with the ten slowest. CI runs the parts side by side with `--part`:
`packages` is the packages list, and the others are parts of the services list, which
the libraries choose themselves (tools/test_list.sh there).

With `--base`, a failure makes the run build that checkout of the compiler and
run the part again with it, on the libraries as they were before the first run.
What fails there the same way is not the change's doing and does not stop it, so a
library that the compiler's main breaks stops no other compiler change. A list that
ends early is never excused: the checks after that did not run.

    python3 -B tools/ecosystem.py run --libraries DIR --kscript BIN --output DIR [--part NAME] [--base DIR]
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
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
import threading
import time

PASS, FAIL, SKIP = "pass", "fail", "skip"
TIMEOUT, MISSING, UNSTABLE = "timeout", "missing", "passed when it was repeated"
SECONDS = 600
# A check that takes longer than this is a warning, before it stops somebody.
SLOW = 120
# The part that is the packages list. Every other one is of the services list.
LISTED = "packages"
# Some library tests race with programs that they kill. So a failed check runs once
# more, but only until this many have failed: a change that breaks much is not unstable.
REPEATS = 3
# The last lines of a failed check, for the log of the run.
SHOWN = 40
CODE = re.compile(r'"code"\s*:\s*"([A-Za-z0-9_.-]+)"|\b(KS_[A-Z0-9_]+)\b')
PACKAGE = re.compile(r"(?:libraries|providers)/kscript-([a-z0-9-]+)/")
EXAMPLE = re.compile(r"examples/([^/]+)/")

PACKAGES, SERVICES = "tools/test_packages.sh", "tools/test_services.sh"
# What the package job of CI builds the tested command with.
FEATURES = "host,mcp,fmt,lsp,debug,ide,fast-build"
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


def case_key(case):
    """A failed case by its file, its name and why it failed."""
    file = str(case.get("file", ""))
    # Without the folder of the checkout, which differs between the two runs.
    found = PACKAGE.search(file) or EXAMPLE.search(file)
    code = (case.get("diagnostic") or {}).get("code") or first_code(json.dumps(case))
    return [file[found.start():] if found else file, str(case.get("name")), str(code)]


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
        row = result(
            subject, "package", f"{check}: {label}", FAIL if failed else PASS,
            diagnostic.get("code") or first_code(json.dumps(first)) if first else None,
            first["name"] if first else None)
        found.append({**row, "cases": sorted(map(case_key, failed))} if failed else row)
    if exit_code != 0 and not any(r["status"] == FAIL for r in found):
        found.append(result("libraries", "package", check, FAIL, None, f"exit {exit_code}"))
    return found


def stop(running):
    """End a check and all that it started, so that none of it runs beside the next one."""
    if hasattr(os, "killpg"):
        os.killpg(running.pid, signal.SIGKILL)
    else:
        running.kill()


def said(text, paths):
    """A digest of the last lines that a failed check printed, or None when it printed nothing.

    Masked is what differs between two runs of one failure: the paths given, temporary
    folders, addresses, long numbers and fractions such as times."""
    for path in sorted(paths, key=len, reverse=True):
        text = text.replace(path, "PATH")
    for folder in {tempfile.gettempdir(), os.path.realpath(tempfile.gettempdir())}:
        text = re.sub(re.escape(folder) + r"""[\\/][^\\/\s"':]+""", "TEMP", text)
    text = re.sub(r"0x[0-9a-f]+|\b[0-9a-f]{16,}\b|\d+\.\d+|\d{4,}", "N", text)
    lines = [line.strip() for line in text.splitlines() if line.strip()][-SHOWN:]
    return hashlib.sha256("\n".join(lines).encode()).hexdigest() if lines else None


# The library list chooses the part. Keep each script with all its arguments,
# Redis launcher and stores. New scripts and scripts that change part fall back
# to default. Balance by the measured times in runs 52284308063 and 52496044228.
LANES = {
    "packages": {
        "long": {"tests/failure_log.py", "tests/reload.py"},
        "interfaces": {"tests/console.py", "tests/library_examples.py", "tests/office.py", "tests/live.py",
                       "tests/static_files.py"},
        "documents": {"tests/documents.py", "tests/docs.py", "tests/file_uploads.py",
                      "tests/http_answers.py", "tests/io_files.py"},
    },
    "rest": {
        "long": {"tests/portable.py", "tests/client_web.py", "tests/report.py"},
        "database": {"tests/database_command.py"},
        "storage": {"tests/storage.py"},
        # Run 52163113557: rooms took 42 s, the three mail checks together 44 s.
        "rooms": {"tests/rooms.py", "tests/library_examples.py", "tests/application.py",
                  "tests/job_blocks.py", "tests/issues_web.py"},
        "mail": {"tests/redis.py", "tests/atomic.py", "tests/mail_smtp.py", "tests/mail.py", "tests/mail_modes.py",
                 "tests/provider_dispatch.py", "libraries/kscript-convert/tests/check.py",
                 "libraries/kscript-routes/tests/plans.py", "tests/destinations.py"},
        "examples": {"tests/readme_examples.py", "tests/ai.py", "tests/ai_errors.py", "tests/ai_config.py",
                     "tests/make_auth.py", "tests/signed_in.py", "tests/client_files.py"},
    },
    "queues": {
        # Both tests use the same downloaded Meilisearch image.
        "long": {"tests/real_images.py", "tests/search_server.py"},
        "projects": {"tests/new_projects.py"},
        "insight": {"tests/queue_insight.py"},
        "state": {"tests/shared_state.py"},
        # The schedule check took 55 s, the remaining default checks 18 s.
        "schedule": {"tests/schedule.py"},
    },
    "deaths": {
        # Do not use --only here. The aggregate death count must still be checked.
        "long": {"tests/worker_deaths.py"},
        "generators": {"tests/make_files.py"},
    },
}


def lane_for(args, part):
    path = args[1]
    if args[:4] == ["-B", "tests/redis_server.py", "python3", "-B"] and len(args) > 4:
        path = args[4]
    return next((lane for lane, paths in LANES[part].items() if path in paths), "default")


def check(args, output, seconds=SECONDS):
    """What `python3 ARGS` does in a list. A failed check is kept and does not end the list."""
    if args[:1] != ["-B"] or not args[1:2] or not args[1].endswith(".py"):
        return subprocess.run([sys.executable, *args]).returncode
    lane = os.environ.get("ECOSYSTEM_LANE", "all")
    part = os.environ.get("KSCRIPT_TEST_PART") or LISTED
    # The state worker had 12 s of checks beside 144 s on projects. Share
    # the independent project cases, keeping explicitly selected calls intact.
    selected = any(arg.split("=", 1)[0] == "--only" for arg in args)
    projects = part == "queues" and args[1] == "tests/new_projects.py" and not selected
    if lane != "all" and lane != lane_for(args, part) and not (projects and lane == "state"):
        return 0
    kept = output / "results.jsonl"
    earlier = [json.loads(line) for line in kept.read_text(encoding="utf-8").splitlines()] if kept.exists() else []
    lock = threading.Lock()

    def execute(command):
        with lock:
            failures = len(broken(earlier))
        row = run_check(command, output, seconds, failures)
        with lock:
            earlier.append(row)
            with kept.open("a", encoding="utf-8") as file:
                file.write(json.dumps(row) + "\n")

    # Only the two generator scripts have independent temporary projects and
    # named subdivisions for every check. Keep the death-count assertion whole.
    generators = lane == "generators" and args[1] == "tests/make_files.py" and not selected
    if generators or (projects and lane in ("projects", "state")):
        parts = subprocess.check_output([sys.executable, *args[:2], "--list"], timeout=30, text=True).split()
        if not parts or len(parts) != len(set(parts)) or any(not re.fullmatch(r"[\w-]+", p) for p in parts):
            raise ValueError(f"Invalid case list from {args[1]}")
        if projects:
            parts = [name for name in parts if name.startswith("matrix-") == (lane == "state")]
        # Start the model matrix's many short cases last. Each free slot takes
        # the next case, including new ones, with the original service and DB.
        parts.sort(key=lambda name: (name != "deployments-sqlite", name.startswith("models-")))
        with ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(execute, ([*args, f"--only={part}"] for part in parts)))
    else:
        execute(args)
    return 0


def run_check(args, output, seconds, failures):
    path = args[1]
    # Without the paths that differ from one machine to the next.
    name = " ".join([path, *(a for a in args[2:] if not os.path.isabs(a))])
    log = output / "logs" / (re.sub(r"[^\w.-]+", "_", name) + ".log")

    def say(*words):
        with open(output / "progress.txt", "a", encoding="utf-8") as progress:
            print(*words, sep="  ", file=progress)

    say("start", name)
    started = time.monotonic()
    # A file and not a pipe: a program that a check leaves behind holds a pipe open.
    with open(log, "wb") as file:
        # Where the output of the last attempt starts.
        last = 0

        def once():
            nonlocal last
            last = log.stat().st_size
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
            if detail == TIMEOUT or failures >= REPEATS:
                status = FAIL
            else:
                say("again", f"{time.monotonic() - started:.0f} s", name)
                status = FAIL if once() else PASS
    found = first_code(log.read_text(encoding="utf-8", errors="replace")) if detail else None
    reason = {}
    if status == FAIL:
        paths = [os.getcwd(), os.environ.get("ECOSYSTEM_OUTPUT", str(output)), *filter(os.path.isabs, args)]
        reason = {"said": said(log.read_bytes()[last:].decode("utf-8", errors="replace"), paths)}
    if status == PASS and detail:
        detail = UNSTABLE
    row = {**result(*describe(path), name, status, found, detail, time.monotonic() - started), **reason}
    say(row["status"], f"{row['seconds']:.0f} s", name)
    return {**row, "log": log.name}


def follow(process, progress, started):
    """Print what the checks say as they say it, until the list ends."""
    first = True
    with open(progress, encoding="utf-8") as heard:
        while True:
            try:
                process.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                pass
            while line := heard.readline():
                if first:
                    print(f"Time before first check  {time.monotonic() - started:.1f} s", flush=True)
                    first = False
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
               "ECOSYSTEM_OUTPUT": str(output), "KSCRIPT_TEST_PART": part or "",
               # The log of a check that is stopped has what it had printed.
               "PYTHONUNBUFFERED": "1"}
        # On Windows a bare `bash` is the one of WSL, whatever PATH says.
        process = subprocess.Popen([shutil.which("bash") or "bash", path, *args], cwd=libraries, env=env,
                                   stdin=subprocess.DEVNULL, stdout=out, stderr=errors)
        code = follow(process, progress, started)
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
    # The packages list adds the .exe itself.
    if part in (None, LISTED):
        results = run_list(PACKAGES, [str(kscript).removesuffix(".exe")], libraries, output)
    if part == LISTED:
        return results
    if service:
        return results + run_list(SERVICES, [str(kscript), str(service)], libraries, output, part)
    return [*results, result(SERVICES, "test", SERVICES, SKIP, detail=MISSING)]


def broken(results):
    return [r for r in results if r["status"] == FAIL]


def blocking(results):
    """The failures that stop the change."""
    return [r for r in broken(results) if not r.get("excused")]


def same(row, other):
    """Whether two failures are the same one. A group of tests may fail no new case."""
    # A list's own row says that it ended early, so checks did not run.
    if row["check"] in (PACKAGES, SERVICES) or any(row[key] != other[key] for key in ("subject", "check")):
        return False
    if "cases" in row:
        return {*map(tuple, row["cases"])} <= {*map(tuple, other.get("cases", []))}
    # A code and an exit status alone can be the same for two reasons, such as a
    # fault of the change and a network that was down for the second run.
    return bool(row.get("said")) and all(row.get(key) == other.get(key) for key in ("code", "detail", "said"))


def excuse(results, before):
    """Mark each failure that the compiler without the change has too."""
    for row in broken(results):
        if any(same(row, other) for other in broken(before)):
            row["excused"] = True


def build(folder):
    """The command of the compiler without the change, built as the tested one is."""
    env = {**os.environ, "CARGO_PROFILE_RELEASE_LTO": "thin", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16"}
    if platform.system() == "Linux":
        subprocess.run(["rustup", "target", "add", "x86_64-unknown-linux-musl"], cwd=folder, check=True)
        env["KSCRIPT_FAST_TARGET"] = "x86_64-unknown-linux-musl"
    subprocess.run(["cargo", "build", "--locked", "--release", "--features", FEATURES, "--bins"],
                   cwd=folder, env=env, check=True)
    return folder / "target" / "release" / ("kscript.exe" if os.name == "nt" else "kscript")


def unstable(results):
    return [r for r in results if r["detail"] == UNSTABLE]


def counts(results):
    return {status: sum(r["status"] == status for r in results) for status in (PASS, FAIL, SKIP)}


def markdown(results, meta):
    """A Markdown report: the broken items first, then a one-line tally."""
    tally = counts(results)
    rows = blocking(results)
    excused = [r for r in broken(results) if r.get("excused")]
    lines = ["## Ecosystem check", "",
             f"kscript-lang `{meta.get('compiler', '?')}` against kscript-libraries "
             f"`{meta.get('libraries', '?')}` on {meta.get('platform', '?')}.", "",
             f"**{len(rows)} broken**, {tally[PASS]} passed, {tally[SKIP]} skipped.", ""]
    if rows:
        lines += ["| Package or example | Check | Result | First code | Failure |", "|---|---|---|---|---|"]
        for r in rows:
            lines.append("| {} | `{}` | {} | {} | {} |".format(
                cell(r["subject"]), cell(r["check"]), r["status"],
                f"`{cell(r['code'])}`" if r["code"] else "none", cell(r["detail"] or "")))
        lines.append("")
    if excused:
        lines += ["Broken without this change too, so it is not stopped. This goes to the compiler's owner:", ""]
        lines += [f"- {cell(r['subject'])} (`{cell(r['check'])}`)" for r in excused]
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


def slowest(results):
    """The ten checks that took longest."""
    return sorted(results, key=lambda r: -r["seconds"])[:10]


def annotations(results):
    """One GitHub error per broken package or example, a warning per unstable one and per slow check."""
    excused = [r for r in broken(results) if r.get("excused")]
    return [f"::{level} title={title}::{name}"
            for level, title, rows in (("error", "Library tests", blocking(results)),
                                       ("warning", "Library tests, broken without this change too", excused),
                                       ("warning", "Library tests", unstable(results)))
            for name in sorted({r["subject"] for r in rows})] + [
        f"::warning title=Slow test::{r['check']} took {r['seconds']:.0f} s" for r in results if r["seconds"] > SLOW]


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
    run.add_argument("--part", help=f"`{LISTED}`, or a part of the services list. Without it, all")
    run.add_argument("--lane", default="all",
                     help="Run a disjoint subset of the scripts in the selected part")
    run.add_argument("--base", type=Path, help="A checkout of the compiler without the change. Built only after a failure")
    args = parser.parse_args(argv)

    if args.lane != "all" and (args.part not in LANES or args.lane not in ("default", *LANES[args.part])):
        parser.error("--lane needs a matching --part")
    os.environ["ECOSYSTEM_LANE"] = args.lane
    if args.part not in (None, LISTED) and not args.service:
        parser.error(f"--part {args.part} needs --service")
    if not args.catalog:
        parser.error("--catalog or KSCRIPT_CATALOG is needed")
    os.environ["KSCRIPT_CATALOG"] = str(args.catalog.resolve())
    libraries, output = args.libraries.resolve(), args.output.resolve()
    shutil.rmtree(output, ignore_errors=True)
    (output / "logs").mkdir(parents=True)
    service = args.service and args.service.resolve()
    with tempfile.TemporaryDirectory() as folder:
        # Kept from before the first run: what a run leaves behind must not fail the next one.
        clean = args.base and Path(shutil.copytree(libraries, Path(folder) / "libraries", symlinks=True))
        results = run_all(libraries, args.kscript.resolve(), output, service, args.part)
        if args.base and broken(results):
            print("Trying the same checks without this change", flush=True)
            (output / "base" / "logs").mkdir(parents=True)
            excuse(results, run_all(clean.resolve(), build(args.base.resolve()), output / "base", service, args.part))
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
    print("The slowest checks:", *(f"{r['seconds']:.0f} s  {r['check']}" for r in slowest(results)), sep="\n")
    if os.environ.get("GITHUB_ACTIONS"):
        print(*annotations(results), sep="\n")
    return 1 if blocking(results) else 0


if __name__ == "__main__":
    sys.exit(main())
