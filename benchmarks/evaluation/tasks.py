"""Run coding tasks against any agent command and record every trial.

`--validate` needs no model: each reference solution must pass its hidden check
and each starter must fail it. `--agent` runs your command once per attempt.
This script calls no service. Whatever the command calls is your responsibility.
Agent-written Go runs unsandboxed, so use a disposable machine for real trials.
"""
import argparse
import json
from pathlib import Path
import shlex
import shutil
import subprocess as sp
import sys
import tempfile
import time

TASKS = Path(__file__).resolve().parent / "tasks"
LANGUAGES = {"kscript": "kscript", "go": "go"}
CONDITIONS = ("no-guide", "quickstart")


def execute(command, cwd, timeout):
    try:
        process = sp.run(command, cwd=cwd, capture_output=True, text=True, timeout=timeout,
                         errors="replace")
        return process.returncode, process.stdout, process.stderr
    except (sp.TimeoutExpired, OSError) as error:
        return None, "", repr(error)


def compile_check(workspace, language, kscript):
    """The only feedback a repair sees. It never includes the hidden check."""
    if language == "kscript":
        command = [kscript, "check", "solution.kscript"]
    else:
        command = ["go", "vet", "solution.go"]
    code, out, err = execute(command, workspace, 120)
    return code == 0, (out + err)[-4000:]


def hidden_check(task, workspace, language, kscript):
    ext = LANGUAGES[language]
    with tempfile.TemporaryDirectory(prefix="kscript-task-") as directory:
        folder = Path(directory)
        solution = workspace / f"solution.{ext}"
        if not solution.is_file() or solution.is_symlink():
            return False, "no solution file"
        shutil.copy(solution, folder)
        shutil.copy(task / "hidden" / f"check.{ext}", folder)
        command = ([kscript, "run", "check.kscript"] if language == "kscript"
                   else ["go", "run", "solution.go", "check.go"])
        code, out, err = execute(command, folder, 120)
        if code == 0 and language == "kscript":
            try:
                out = json.loads(out)["result"]["output"] + "\n"
            except (ValueError, KeyError, TypeError):
                pass
        expected = (task / "hidden/expected.txt").read_text(encoding="utf-8")
        passed = code == 0 and out.strip() == expected.strip()
        return passed, (out + err)[-4000:]


def prepare(task, workspace, language, condition, kscript):
    """A fresh workspace holds the prompt and the starter, never solutions or checks."""
    ext = LANGUAGES[language]
    shutil.copy(task / "prompt.md", workspace)
    shutil.copy(task / "starter" / f"solution.{ext}", workspace)
    if condition == "quickstart" and language == "kscript":
        code, out, err = execute([kscript, "docs", "--quickstart"], workspace, 60)
        if code != 0:
            raise RuntimeError(f"no quickstart guide: {(out + err)[-500:]}")
        (workspace / "GUIDE.md").write_text(out, encoding="utf-8")


def trial(task, language, args):
    record = {"task": task.name, "language": language, "condition": args.condition, "attempts": []}
    with tempfile.TemporaryDirectory(prefix="kscript-task-") as directory:
        workspace = Path(directory)
        try:
            prepare(task, workspace, language, args.condition, args.kscript)
        except (RuntimeError, OSError) as error:
            return record | {"passed": False, "error": str(error)}
        for attempt in range(args.repairs + 1):
            command = [part.replace("{workspace}", str(workspace)) for part in args.agent]
            start = time.monotonic()
            code, out, err = execute(command, workspace, args.timeout)
            seconds = round(time.monotonic() - start, 3)
            compiled, diagnostics = compile_check(workspace, language, args.kscript)
            passed, result = hidden_check(task, workspace, language, args.kscript)
            solution = workspace / f"solution.{LANGUAGES[language]}"
            row = {"attempt": attempt, "agentExit": code, "seconds": seconds, "compiled": compiled,
                   "passed": passed, "agentOutput": (out + err)[-4000:], "diagnostics": diagnostics,
                   "checkOutput": result,
                   "solution": solution.read_text(errors="replace")[:20000]
                   if solution.is_file() and not solution.is_symlink() else None}
            metrics = workspace / "metrics.json"
            if metrics.is_file() and not metrics.is_symlink():
                row["metrics"] = metrics.read_text(errors="replace")[:4000]
                metrics.unlink()
            record["attempts"].append(row)
            if passed:
                break
            (workspace / "feedback.txt").write_text(
                diagnostics if not compiled else "It compiles but does not behave as the prompt says.\n",
                encoding="utf-8")
    return record | {"passed": record["attempts"][-1]["passed"]}


def validate(tasks, languages, kscript):
    rows = []
    for task in tasks:
        for language in languages:
            results = {}
            for kind in ("starter", "solution"):
                passed, detail = hidden_check(task, task / kind, language, kscript)
                results[kind] = passed
                if kind == "solution" and not passed:
                    results["detail"] = detail
            rows.append({"task": task.name, "language": language,
                         "referencePasses": results["solution"], "starterFails": not results["starter"]}
                        | ({"detail": results["detail"]} if "detail" in results else {}))
    return rows


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--validate", action="store_true")
    mode.add_argument("--agent", type=shlex.split,
                      help="quoted command run in the workspace; {workspace} is replaced")
    parser.add_argument("--kscript", type=Path, required=True)
    parser.add_argument("--tasks", type=Path, default=TASKS, help="a private held-out set goes here")
    parser.add_argument("--language", action="append", choices=LANGUAGES)
    parser.add_argument("--condition", choices=CONDITIONS, default="no-guide")
    parser.add_argument("--model", help="recorded model name and version, required with --agent")
    parser.add_argument("--trials", type=int, default=5)
    parser.add_argument("--repairs", type=int, default=3)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--output", type=Path, help="new JSON file")
    args = parser.parse_args(argv)
    if args.agent and (not args.model or not args.output):
        parser.error("--agent needs --model and --output")
    if args.output and args.output.exists():
        parser.error("--output must be a new file")
    args.kscript = args.kscript.resolve(strict=True)
    languages = args.language or list(LANGUAGES)
    # Production builds have no `docs`. Stop before every KScript trial is recorded as a model failure.
    if args.agent and args.condition == "quickstart" and "kscript" in languages:
        code, out, err = execute([args.kscript, "docs", "--quickstart"], None, 60)
        if code != 0:
            parser.error("--condition quickstart needs a developer kscript with a catalogue: " + (out + err)[-500:])
    tasks = sorted(p for p in args.tasks.resolve().iterdir() if (p / "prompt.md").is_file())
    if not tasks:
        parser.error("no tasks found")
    report = {"model": args.model, "condition": args.condition, "repairs": args.repairs,
              "startUTC": time.strftime("%FT%TZ", time.gmtime())}
    if args.validate:
        report["validation"] = validate(tasks, languages, args.kscript)
        ok = all(r["referencePasses"] and r["starterFails"] for r in report["validation"])
    else:
        report["trials"] = []
        for task in tasks:
            for language in languages:
                for number in range(args.trials):
                    report["trials"].append(trial(task, language, args) | {"trial": number})
                    # Rewrite after each trial so an interrupted run keeps its failures.
                    args.output.write_text(json.dumps(report) + "\n", encoding="utf-8")
        ok = True
    if args.output:
        args.output.write_text(json.dumps(report) + "\n", encoding="utf-8")
    for row in report.get("validation", report.get("trials", [])):
        print(json.dumps({k: v for k, v in row.items() if k != "attempts"}))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
