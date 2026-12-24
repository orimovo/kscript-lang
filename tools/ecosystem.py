"""Ecosystem check: run every kscript-libraries test and example against this compiler.

Compiler changes have repeatedly broken libraries without notice. This runs the
libraries' own entry points (the list in their CI workflow), keeps going after
failures, and reports each broken package or example with the failing check and
the first diagnostic code. It only runs the libraries' tests: it never installs
packages, fetches code or widens any grant.

    python3 -B tools/ecosystem.py run --libraries DIR --kscript BIN --output DIR
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

PASS, FAIL, SKIP = "pass", "fail", "skip"
TIMEOUT, MISSING = "timeout", "missing"
DEFAULT_TIMEOUT = 900
CODE = re.compile(r'"code"\s*:\s*"([A-Za-z0-9_.-]+)"|\b(KS_[A-Z0-9_]+)\b')
PACKAGE = re.compile(r"(?:libraries|providers)/kscript-([a-z0-9-]+)/")
EXAMPLE = re.compile(r"examples/([^/]+)/")
SCRIPT = re.compile(r"-B\s+\"?([A-Za-z0-9_./-]+\.py)\"?")

# Argument tokens, resolved at run time.
CLI, SERVICE, CATALOG = "{cli}", "{service}", "{catalog}"
# Needs: a native service binary, and a private PostgreSQL on top of it.
SERVICE_NEED, POSTGRES_NEED = "service", "postgres"


def script(path, *args, needs=None):
    return {"path": path, "args": (CLI, *args), "needs": needs}


def bare(path):
    """A check that takes no compiler argument."""
    return {"path": path, "args": (), "needs": None}


# Mirrors the libraries job in kscript-libraries .github/workflows/libraries.yml
# and the tools/test_*.sh lists it runs. unlisted() reports any script that they
# gain and this list lacks.
SCRIPTS = [
    *(bare(f"tests/{name}.py") for name in ("builds", "catalog", "compiler_range", "orm_sql", "releases")),
    bare("tools/releases.py"),
    *(script(f"tests/{name}.py") for name in (
        "web", "middleware", "typed_input", "router", "i18n", "localized")),
    *(script(f"examples/{name}/check.py") for name in ("calendar", "codecs", "deploy")),
    *(script(f"tests/{name}.py") for name in (
        "graph", "mask", "xml", "providers", "docker", "latex", "debug", "docs")),
    script("tests/ide/grammar.py"), script("tests/ide/check.py", "--editor"),
    script("tests/provider_dispatch.py", needs=SERVICE_NEED),
    script("libraries/kscript-run/tests/plans.py", needs=SERVICE_NEED),
    script("libraries/kscript-convert/tests/check.py", needs=SERVICE_NEED),
    *(script(f"providers/kscript-{name}/tests/check.py", "--native", needs=SERVICE_NEED)
      for name in ("server", "systemd")),
    script("providers/kscript-docs-site/tests/check.py", needs=SERVICE_NEED),
    script("providers/kscript-static-site/tests/check.py", needs=SERVICE_NEED),
    script("tests/view_render.py", needs=SERVICE_NEED),
    *(script(f"tests/{name}.py", SERVICE, needs=SERVICE_NEED) for name in ("shared_state", "job_blocks")),
    *(script(f"providers/kscript-{name}/tests/plans.py", needs=SERVICE_NEED)
      for name in ("fly", "kubernetes", "backups")),
    *(script(f"libraries/kscript-{name}/tests/plans.py", needs=SERVICE_NEED)
      for name in ("service-plan", "routes")),
    script("tests/adapter_integrity.py", CATALOG, needs=SERVICE_NEED),
    *(script(f"tests/{name}.py", SERVICE, needs=POSTGRES_NEED) for name in ("storage", "migration")),
    *(script(f"tests/{name}.py", SERVICE, needs=SERVICE_NEED) for name in (
        "identity", "browser_auth", "openapi", "mail", "ai", "queue_ops", "workers",
        "webstack", "reactive", "application", "fullstack", "readme_examples", "delivery")),
    script("tests/portable.py", needs=SERVICE_NEED),
]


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


def run_script(item, context, run=subprocess.run, clock=time.monotonic):
    """Run one script and classify it. `run` is injectable for tests."""
    subject, kind = describe(item["path"])
    check = item["path"]
    needs = item["needs"]
    if needs and not context.get("service"):
        return result(subject, kind, check, SKIP, detail=MISSING), ""
    if needs == POSTGRES_NEED and not context.get("postgres"):
        return result(subject, kind, check, SKIP, detail=MISSING), ""
    if not (Path(context["libraries"]) / item["path"]).is_file():
        return result(subject, kind, check, FAIL, detail=MISSING), ""
    values = {"{cli}": context["kscript"], "{service}": context.get("service") or "",
              "{catalog}": context.get("catalog") or ""}
    command = [sys.executable, "-B", item["path"], *(values.get(a, a) for a in item["args"])]
    env = dict(os.environ, PYTHONUTF8="1")
    env.pop("KSCRIPT_TEST_POSTGRES", None)
    if needs == POSTGRES_NEED:
        env["KSCRIPT_TEST_POSTGRES"] = context["postgres"]
    started = clock()
    try:
        done = run(command, cwd=context["libraries"], env=env, capture_output=True,
                   text=True, timeout=context.get("timeout", DEFAULT_TIMEOUT), errors="replace")
    except subprocess.TimeoutExpired as error:
        text = (error.stdout or "") if isinstance(error.stdout, str) else ""
        return result(subject, kind, check, FAIL, first_code(text), TIMEOUT, clock() - started), text
    text = (done.stdout or "") + (done.stderr or "")
    ok = done.returncode == 0
    return result(subject, kind, check, PASS if ok else FAIL, None if ok else first_code(text),
                  None if ok else f"exit {done.returncode}", clock() - started), text


def run_all(context, run=subprocess.run, clock=time.monotonic, logs=None):
    """Run every item, whatever fails, and return all results."""
    results = []
    started = clock()
    try:
        done = run([context["kscript"], "test", "libraries"], cwd=context["libraries"],
                   capture_output=True, text=True, errors="replace",
                   timeout=context.get("timeout", DEFAULT_TIMEOUT))
        found = library_results(done.stdout, done.returncode)
        text = done.stdout + done.stderr
    except (subprocess.TimeoutExpired, OSError) as error:
        found = [result("libraries", "package", "kscript test libraries", FAIL,
                        detail=TIMEOUT if isinstance(error, subprocess.TimeoutExpired) else MISSING)]
        text = ""
    for entry in found:
        entry["seconds"] = round(clock() - started, 1)
    results += found
    if logs:
        logs("kscript-test-libraries", text)
    for item in SCRIPTS:
        entry, text = run_script(item, context, run, clock)
        results.append(entry)
        if logs:
            logs(item["path"].replace("/", "_"), text)
    return results


def unlisted(workflow_text):
    """Scripts the libraries workflow runs that SCRIPTS does not (paths with variables are skipped)."""
    known = {item["path"] for item in SCRIPTS}
    seen = {m.group(1) for m in SCRIPT.finditer(workflow_text) if "$" not in m.group(1)}
    # Not compiler checks: they build or test the libraries' own tooling and registry binary.
    tooling = {"tools/catalog.py", "tools/editor_update.py", "tools/builds.py", "tests/registry.py",
               "tests/cut_release.py"}
    return sorted(seen - known - tooling)


def broken(results):
    return [r for r in results if r["status"] == FAIL]


def counts(results):
    return {status: sum(r["status"] == status for r in results) for status in (PASS, FAIL, SKIP)}


def markdown(results, meta, missing=()):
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
    for path in missing:
        lines.append(f"Not in the ecosystem list yet: `{cell(path)}`.")
    skipped = [r for r in results if r["status"] == SKIP]
    if skipped:
        lines += ["", "<details><summary>Skipped</summary>", ""]
        lines += [f"- {cell(r['subject'])} (`{cell(r['check'])}`)" for r in skipped]
        lines += ["", "</details>"]
    return "\n".join(lines) + "\n"


def cell(value):
    return str(value or "").replace("|", "\\|").replace("\n", " ")[:200]


def annotations(results):
    """One GitHub warning per broken package or example."""
    names = sorted({r["subject"] for r in broken(results)})
    return [f"::warning title=Ecosystem::{name}" for name in names]


def git_revision(folder):
    try:
        return subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=folder, text=True,
                              capture_output=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    run = sub.add_parser("run")
    run.add_argument("--libraries", type=Path, required=True)
    run.add_argument("--kscript", type=Path, required=True)
    run.add_argument("--output", type=Path, required=True)
    run.add_argument("--catalog", type=Path)
    run.add_argument("--service", type=Path)
    run.add_argument("--postgres")
    run.add_argument("--timeout", type=int, default=DEFAULT_TIMEOUT)
    run.add_argument("--platform", default=sys.platform)
    run.add_argument("--compiler-dir", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args(argv)

    libraries = args.libraries.resolve()
    context = {"libraries": str(libraries), "kscript": str(args.kscript.resolve()),
               "catalog": str(args.catalog.resolve()) if args.catalog else os.environ.get("KSCRIPT_CATALOG", ""),
               "service": str(args.service.resolve()) if args.service else None,
               "postgres": args.postgres, "timeout": args.timeout}
    args.output.mkdir(parents=True, exist_ok=True)
    logs = args.output / "logs"
    logs.mkdir(exist_ok=True)

    def keep(name, text):
        (logs / f"{name}.log").write_text(text, encoding="utf-8", errors="replace")

    results = run_all(context, logs=keep)
    lists = [libraries / ".github/workflows/libraries.yml", *sorted((libraries / "tools").glob("test_*.sh"))]
    missing = unlisted("\n".join(path.read_text(encoding="utf-8") for path in lists if path.is_file()))
    meta = {"compiler": git_revision(args.compiler_dir), "libraries": git_revision(libraries),
            "platform": args.platform}
    (args.output / "ecosystem.json").write_text(
        json.dumps({"meta": meta, "counts": counts(results), "results": results, "unlisted": missing},
                   indent=2) + "\n", encoding="utf-8")
    report = markdown(results, meta, missing)
    (args.output / "ecosystem.md").write_text(report, encoding="utf-8")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(report)
    print(report)
    for line in annotations(results) + [f"::warning title=Ecosystem list::{p}" for p in missing]:
        if os.environ.get("GITHUB_ACTIONS"):
            print(line)
    return 1 if broken(results) else 0


if __name__ == "__main__":
    sys.exit(main())
