#!/usr/bin/env python3
"""Every sample of the C# KScript, and what native makes of it.

The originals are samples/ of orimovo/kscript at REVISION. They are read, never
changed and never copied here. A converted sample keeps its path below
examples/samples/. tests/samples/ holds the rest:

  csharp.json  what C# VERSION does with each file: `baseline` writes it
  gaps/*.json  each difference and the files it touches, one file for each
               batch of conversions, so that batches do not meet
  refused/*.json  what native's `check` says of each converted file that it
               refuses, reviewed once, one file for each batch

`inventory` prints a table of every sample from those and the converted files,
so no row is counted by hand. It is not kept in git: every batch would change
it. With `--check` it prints nothing and fails where the rows do not fit the
samples. `native` runs the converted samples and compares with
what C# did, on the VM and as a built program. It needs no C#.

  python3 -B tools/samples.py baseline --original DIR --reference KSCRIPT
  python3 -B tools/samples.py inventory [--check]
  python3 -B tools/samples.py native --kscript KSCRIPT

KSCRIPT_SAMPLES_VM=1 leaves the built programs out, for the quick checks of a
pull request. The full run, which every change needs to land, builds them.

A sample whose project grants a library the service needs kscript-services of
the pinned catalogue beside KSCRIPT_CATALOG: tools/catalogue.py fetch --services.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
CONVERTED = ROOT / "examples/samples"
RECORD = ROOT / "tests/samples"
REVISION = "86248ad2"
VERSION = "0.72.0"
# The one place where two right outputs are made equal. Each rule names why.
NORMALISE = (
    # A test of `budget(..)` prints how long it took.
    (re.compile(r"\b\d+(?:\.\d+)? ?ms\b"), "<time>"),
)


# What a test checks, so that a conversion cannot quietly check less.
CHECKS = re.compile(r"\b(?:expect|budget)\s*\(")
NATIVE_CHECKS = re.compile(r"\bassert\s*\(|\btest\.(?:equal|different|contains|startsWith|endsWith|near|matches|"
                           r"length|has|fails|within|expect)\s*\(")
TEXT = re.compile(r"```.*?```|'(?:\\.|[^'\\\n])*'|\"(?:\\.|[^\"\\\n])*\"|//[^\n]*|/\*.*?\*/", re.S)


def checks(pattern, path):
    """How many checks a file writes, outside its text and comments."""
    return len(pattern.findall(TEXT.sub(" ", path.read_text(encoding="utf-8"))))


# What native prints differently by a decision: applied to what C# printed only.
AS_NATIVE_PRINTS = (
    # 02-021: money prints as its literal, GBP12.50 and -GBP12.50.
    (re.compile(r"\b([A-Z]{3}) -(?=\d)"), r"-\1"),
    (re.compile(r"\b([A-Z]{3}) (?=\d+\.\d\d\b)"), r"\1"),
)


def expected(text):
    for pattern, shown in AS_NATIVE_PRINTS:
        text = pattern.sub(shown, text)
    return normalised(text)


# A gap that many samples meet can be looked past in the scratch copy, so that it
# hides no second difference. The samples themselves are never rewritten. Each
# entry takes a file's text and gives the text past that gap.
PAST = {}

# What native has to be told where C# needed nothing. A test never gets a way to
# another computer: `--service local` has no provider for one, and `--listen` is
# a loopback address. A library of this list, and no other, gets the grant that
# its own README asks for, in the scratch copy. A grant of `listen` opens nothing
# without `--listen`.
GRANTED = {name: "service" for name in ("kscript/ai", "kscript/auth", "kscript/crypto", "kscript/database",
                                        "kscript/job", "kscript/orm", "kscript/queue", "kscript/shared", "kscript/sql")}
GRANTED["kscript/routes"] = "listen"
# Its sockets need `listen` and its rooms the shared store of the service.
GRANTED["kscript/rooms"] = "service listen"
# kscript/orm calls the application's own functions back, which need this right
# where they use the service. `lib add` has no flag for it: only auth-app.
HANDLERS = {"samples/auth-app": "kscript/orm"}
DATABASE = re.compile(r'(?m)^import "kscript/(?:database|orm|sql)"')
SOCKETS = re.compile(r"\btest\.(?:server|listen|mailServer)\(")
SERVICES = "kscript-services" + (".exe" if os.name == "nt" else "")


def normalised(text):
    for pattern, shown in NORMALISE:
        text = pattern.sub(shown, text)
    return text


def load(name, root=RECORD):
    return json.loads((root / name).read_text(encoding="utf-8"))


def originals(root):
    return sorted(path.relative_to(root).as_posix() for path in (root / "samples").rglob("*.kscript"))


def project_of(root, path):
    """The folder of the nearest kscript.json, else the file's own."""
    for folder in (root / path).parents:
        if (folder / "kscript.json").is_file():
            return folder
        if folder == root:
            break
    return (root / path).parent


def kind_of(root, path):
    if path.endswith(".test.kscript"):
        return "test"
    return "program" if Path(path).name == "main.kscript" else "file"


def run(command, cwd, env=None, timeout=120):
    try:
        done = subprocess.run(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                              text=True, encoding="utf-8", errors="replace", timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"code": None, "out": "", "err": "timeout"}
    return {"code": done.returncode, "out": done.stdout, "err": done.stderr}


def junit(path):
    cases = []
    for case in ET.parse(path).getroot().iter("testcase"):
        bad = case.find("failure") is not None or case.find("error") is not None
        state = "failed" if bad else "skipped" if case.find("skipped") is not None else "passed"
        cases.append([case.get("name"), state])
    return cases


def baseline(original, reference):
    """What C# does. Run it with no network: a sample may name a host."""
    found = {}
    with tempfile.TemporaryDirectory(prefix="kscript samples ") as temporary:
        root = Path(temporary).resolve()
        shutil.copytree(original / "samples", root / "samples")
        shutil.copytree(original / "libraries", root / "libraries")
        env = dict(os.environ, HOME=str(root), NO_COLOR="1")
        for path in originals(root):
            kind = kind_of(root, path)
            row = {"kind": kind}
            if kind == "test":
                report = root / "report.xml"
                report.unlink(missing_ok=True)
                done = run([reference, "test", path, "--junit", str(report)], root, env)
                row["cases"] = junit(report) if report.is_file() else []
                row["checks"] = checks(CHECKS, root / path)
                row["passes"] = done["code"] == 0 and all(state != "failed" for _, state in row["cases"])
            else:
                checked = run([reference, "check", path, "--output", "json"], root, env)
                row["passes"] = checked["code"] == 0
                if not row["passes"]:
                    row["errors"] = csharp_errors(root, checked["out"])
                if kind == "program":
                    done = run([reference, Path(path).name], (root / path).parent, env)
                    row.update(code=done["code"], output=done["out"].replace(str(root), "<root>"),
                               passes=row["passes"] and done["code"] == 0)
            found[path] = row
    return {"revision": REVISION, "version": VERSION, "samples": found}


def differences_of(folder):
    """The differences of every batch, each defined once. Another batch adds its
    files to a difference with only its id and files."""
    entries = [entry for file in sorted(folder.glob("*.json"))
               for entry in json.loads(file.read_text(encoding="utf-8"))["differences"]]
    found = {}
    for entry in entries:
        if "what" in entry:
            if entry["id"] in found:
                raise ValueError(f"{entry['id']} is defined twice")
            found[entry["id"]] = dict(entry, files=list(entry["files"]))
    for entry in entries:
        if "what" not in entry:
            if entry["id"] not in found or set(entry) != {"id", "files"}:
                raise ValueError(f"{entry['id']}: add only files to a difference that is defined")
            found[entry["id"]]["files"] += entry["files"]
    return list(found.values())


def word_at(root, file, line, column):
    """The word a mistake points at, without the old `$` and `@`: the same in
    both spellings, where the column is not."""
    try:
        text = (root / file).read_text(encoding="utf-8").split("\n")[line - 1][column - 1:]
    except (OSError, IndexError):
        return ""
    found = re.match(r"""[$@'"`]*(\w+|\S?)""", text)
    return found[1]


def csharp_errors(root, output):
    """The errors of `kscript check --output json` of the C# program."""
    return [{"file": problem["file"].replace("\\", "/"), "code": problem["code"], "line": problem["line"],
             "column": problem["column"], "at": word_at(root, problem["file"], problem["line"], problem["column"]),
             "message": problem["message"].replace(str(root), "<root>")}
            for problem in json.loads(output)["problems"] if problem["severity"] == "error"]


def native_errors(work, cwd, output):
    """The errors of `kscript check --json`, with the word each points at."""
    data = json.loads(output)
    found = []
    for problem in data.get("diagnostics") or data.get("result", {}).get("diagnostics", []):
        if problem.get("severity", "error") != "error":
            continue
        file = (cwd / problem["file"]).resolve().relative_to(work.parent).as_posix() if "file" in problem else ""
        line, column = problem.get("span", {}).get("line", 0), problem.get("span", {}).get("column", 0)
        found.append({"file": file, "code": problem["code"], "line": line, "column": column,
                      "at": word_at(work.parent, file, line, column)})
    return found


def refused_of(folder):
    """What native says of the files it refuses, from every batch."""
    found = {}
    for file in sorted(folder.glob("*.json")):
        for path, errors in json.loads(file.read_text(encoding="utf-8")).items():
            if path in found:
                raise ValueError(f"{path} is recorded as refused twice")
            found[path] = errors
    return found


def refusal_problems(theirs, ours, recorded, known):
    """What is wrong with how native checks a file: theirs and ours are the
    errors of C# and of native. A file that C# accepts has none."""
    problems = []
    said = [{name: error[name] for name in ("file", "code", "line", "column")} for error in ours]
    if said != recorded:
        problems.append(f"check is not as recorded. Native says {json.dumps(said)}")
    place = lambda errors: sorted((e["file"], e["line"], e["at"]) for e in errors)
    same = place(theirs) == place(ours)
    listed = [item for item in known if item["kind"] in ("gap", "on purpose")]
    if not same and not listed:
        problems.append(f"C# reports {len(theirs)} at {place(theirs)}, native {len(ours)} at {place(ours)}: "
                        "a gap or a decision has to list the file")
    # `check` says nothing of how a file that C# accepts behaves, so a gap of
    # such a file is not closed by it.
    if same and theirs and any(item["kind"] == "gap" for item in listed):
        problems.append("checks as on C# now. Close its gap in tests/samples/gaps/")
    return problems


def added_of(folder):
    """The files a conversion needed that have no original, each with why."""
    return {entry["file"]: entry["why"] for file in sorted(folder.glob("*.json"))
            for entry in json.loads(file.read_text(encoding="utf-8")).get("added", [])}


def wrong_of(folder):
    """The added files that are faulty on purpose: a test asks about each."""
    return {entry["file"] for file in sorted(folder.glob("*.json"))
            for entry in json.loads(file.read_text(encoding="utf-8")).get("added", []) if entry.get("wrong")}


def added_problems(kscript, work, added, env, wrong=()):
    """What is wrong with the files that have no original. Nothing of C# can be
    compared with them, so each has to say why it is there and pass `check`, a
    test its own cases."""
    found = []
    for path, why in sorted(added.items()):
        file = work.parent / path
        if not why.strip():
            found.append(f"{path}: added without saying why")
        if not file.is_file():
            found.append(f"{path}: listed as added, and not there")
            continue
        # A test of our own is run: `check` would not show that it holds.
        if path.endswith(".test.kscript"):
            # It can ask the app, which `rights_of` does not see from its imports.
            service = ["--service", "local"] if needs_service(project_in(work, path)) else []
            # What the project keeps in data/ it may read, in the scratch copy.
            data = project_in(work, path) / "data"
            read = ["--read", str(data)] if data.is_dir() else []
            command = [kscript, "test", path, *service, *read, "--json"]
            done = run(command, work.parent, env)
        else:
            done = run([kscript, "check", file.name, "--json"], file.parent, env)
        if path in wrong:
            if done["code"] == 0:
                found.append(f"{path}: added as faulty, and passes check")
        elif done["code"] != 0:
            found.append(f"{path}: an added file does not pass check: {(done['out'] + done['err'])[:600]}")
    return found


def gaps(differences):
    """What touches each file. An entry is a file, or for a test file
    `file::test name`. A gap keeps native from doing the same; a file that is
    `worked around` does the same, written around what the row says."""
    of = {}
    for item in differences:
        if item["kind"] not in ("gap", "on purpose", "worked around") or not item["what"]:
            raise ValueError(f"{item['id']}: a difference is a gap, on purpose or worked around, and says what")
        if item["kind"] == "on purpose" and not re.search(r"\b\d\d-\d\d\d\b|\.md:\d+", item.get("decision", "")):
            raise ValueError(f"{item['id']}: on purpose names its plans/parity row or the line that decides it")
        for entry in item["files"]:
            path, _, case = entry.partition("::")
            how = item.get("fails", {}).get(entry)
            if "gives" in item:
                if item["gives"] != "read" or item["kind"] == "gap":
                    raise ValueError(f"{item['id']}: only a difference that is no gap gives a test `read`")
                if path.endswith(".test.kscript") and not case:
                    raise ValueError(f"{item['id']}: {entry} names the test that gets `read`")
            if item["kind"] == "gap":
                # Without one of these, any other failure or output would do.
                looked_past = {"past", "instead"} & set(item)
                if path.endswith("/main.kscript") and not looked_past:
                    raise ValueError(f"{item['id']}: a gap of a program says how it is looked past")
                if path.endswith(".test.kscript") and not (case and (looked_past or how)):
                    raise ValueError(f"{item['id']}: {entry} names a test and its `past`, `instead` or `fails`")
            of.setdefault(path, []).append(dict(item, case=case, fails=how))
    return of


ON_PURPOSE = "same result, native spelling or on purpose"


AFTER_THE_MOVE = "gap, after the move"


def state_of(path, converted, differences):
    # A file written around something counts as the row it is written around.
    open_rows = [item for item in differences.get(path, []) if item["kind"] in ("gap", "worked around")]
    if open_rows:
        return AFTER_THE_MOVE if all(item.get("after") for item in open_rows) else "gap"
    if not converted:
        return "not yet converted"
    on_purpose = any(item["kind"] == "on purpose" for item in differences.get(path, []))
    return ON_PURPOSE if on_purpose else "same"


# Where a silent difference is told to the person before they move.
MOVING = "docs/moving-from-csharp.md"


def silent_problems(root, record):
    """A difference that is on purpose and `silent` gives another answer with no
    error, so the moving page has to say it. A line there names its row."""
    page = root / MOVING
    told = set(re.findall(r"^\| ([A-Z]-\d+) \|", page.read_text(encoding="utf-8").partition("\n## ")[0], re.M)
               if page.is_file() else ())
    found = [f"{item['id']} is silent and on purpose, and {MOVING} does not say it" for item in record
             if item.get("silent") and item["kind"] == "on purpose" and item["id"] not in told]
    known = {item["id"] for item in record}
    return found + [f"{MOVING} names {name}, which is no row" for name in sorted(told - known)]


def kept_mistake(path, sample):
    """A file that is wrong on purpose, which the tests beside it ask about."""
    return "/mistakes/" in path and sample["kind"] != "test" and not sample["passes"]


def inventory(root=ROOT):
    csharp = load("csharp.json", root / "tests/samples")
    record = differences_of(root / "tests/samples/gaps")
    differences = gaps(record)
    if problems := silent_problems(root, record):
        raise ValueError("; ".join(problems))
    samples = csharp["samples"]
    added = added_of(root / "tests/samples/gaps")
    unknown = set(differences) - set(samples) - set(added)
    for path in (root / "examples/samples").rglob("*.kscript"):
        if path.relative_to(root / "examples").as_posix() not in {*samples, *added}:
            unknown.add(path.relative_to(root).as_posix())
    if unknown:
        raise ValueError(f"No such original: {', '.join(sorted(unknown))}")

    rows, states = [], {}
    for path, sample in sorted(samples.items()):
        converted = (root / "examples" / path).is_file()
        state = state_of(path, converted, differences)
        states[state] = states.get(state, 0) + 1
        cases = sample.get("cases")
        passes = "yes" if sample["passes"] else "no"
        if kept_mistake(path, sample):
            passes = "refuses it, as meant"
        if cases is not None:
            passes += f", {sum(state == 'passed' for _, state in cases)} of {len(cases)}"
        names = ", ".join(sorted({item["id"] for item in differences.get(path, [])}))
        rows.append(f"| `{path}` | {sample['kind']} | {passes} | {'yes' if converted else 'no'} | "
                    f"{state}{' (' + names + ')' if names else ''} |")

    tests = [sample for sample in samples.values() if sample["kind"] == "test"]
    cases = [state for sample in tests for _, state in sample["cases"]]
    lines = [
        "# The C# samples on native",
        "",
        f"Written by `python3 -B tools/samples.py inventory`. Do not edit or count by hand. Originals: `samples/` of "
        f"[orimovo/kscript](https://github.com/orimovo/kscript) at `{csharp['revision']}`, run with C# "
        f"{csharp['version']}. A converted sample has the same path under examples/samples.",
        "",
        "**Whoever writes a sample differently adds a row under [Differences](#differences), also when the output is "
        "the same.** The same thing in the native spelling of the language itself (decided 24 December) needs none; "
        "a library, a function or a way round that has to be used instead does.",
        "",
        "| | Count |",
        "| --- | ---: |",
        f"| Sample files | {len(samples)} |",
        f"| C# passes: tests run and pass, other files check | {sum(s['passes'] for s in samples.values())} |",
        f"| Mistakes kept on purpose, which C# refuses | {sum(kept_mistake(p, s) for p, s in samples.items())} |",
        f"| Anything else that C# fails | "
        f"{sum(not s['passes'] and not kept_mistake(p, s) for p, s in samples.items())} |",
        f"| Test files, and their tests that C# passes | {len(tests)}, {cases.count('passed')} of {len(cases)} |",
        *[f"| {name.capitalize()} | {states.get(name, 0)} |"
          for name in ("same", ON_PURPOSE, "gap", AFTER_THE_MOVE, "not yet converted")],
        "",
        "## Differences",
        "",
        "| Id | Kind | What | Files |",
        "| --- | --- | --- | ---: |",
        *[f"| {item['id']} | {item['kind']}{', ' + item['decision'] if item.get('decision') else ''} | "
          f"{item['what']} | {len(item['files'])} |" for item in record],
        "",
        *(["## Added files", "", "Needed by a conversion, with no original:", "",
           *[f"- `{file}`: {why}" for file, why in sorted(added.items())], ""] if added else []),
        "## Every sample",
        "",
        "| Original | Kind | C# passes | Converted | State |",
        "| --- | --- | --- | --- | --- |",
        *rows,
        "",
    ]
    return "\n".join(lines)


def native_cases(report):
    data = json.loads(report)["result"]
    return data["cases"]


def projects_of(work):
    """The samples' folder, and each folder in it with a kscript.json of its own."""
    return [work, *sorted(file.parent for file in work.rglob("kscript.json") if file.parent != work
                          and not {"libraries", ".kscript"} & set(file.relative_to(work).parts))]


def project_in(work, path):
    """The project of a file of the scratch copy: its nearest."""
    file = work.parent / path
    return next(folder for folder in file.parents if folder == work or (folder / "kscript.json").is_file())


def served(project):
    """The libraries that the project's manifest grants the service."""
    manifest = project / "kscript.json"
    if not manifest.is_file():
        return set()
    # A manifest can hold lines that are only a comment.
    text = re.sub(r"(?m)^\s*//.*$", "", manifest.read_text(encoding="utf-8"))
    dependencies = json.loads(text).get("dependencies", {})
    return {name for name, entry in dependencies.items() if isinstance(entry, dict) and entry.get("service") is True}


def needs_service(project):
    return bool(served(project))


# What a file imports, and the files of its own that it names: an import, or a
# script or site that a test starts.
IMPORTED = re.compile(r"""(?m)^import ["'](kscript/[a-z0-9-]+)["']""")
NAMED = re.compile(r"""["']([^"'\n]+\.kscript)["']""")


def uses_service(file, names):
    """Whether a file, or any file it names, imports one of these libraries."""
    seen, left = set(), [file]
    while left:
        found = left.pop().resolve()
        if found in seen or not found.is_file():
            continue
        seen.add(found)
        text = found.read_text(encoding="utf-8")
        if names.intersection(IMPORTED.findall(text)):
            return True
        left += [found.parent / name for name in NAMED.findall(text)]
    return False


def free_port():
    with socket.socket() as found:
        found.bind(("127.0.0.1", 0))
        return found.getsockname()[1]


def rights_of(work, path):
    """The flags a test file is run with: fresh data where it reaches a library
    that its project grants the service, and a loopback listener where it serves
    a site. No other file gets the service: under `--service` a `test.cli` of
    `run` answers KS_USAGE."""
    flags = []
    if uses_service(work.parent / path, served(project_in(work, path))):
        flags += ["--service", "local"]
    if SOCKETS.search((work.parent / path).read_text(encoding="utf-8")):
        flags += ["--listen", f"127.0.0.1:{free_port()}"]
    return flags


def with_services(kscript, folder, env):
    """A copy of kscript with kscript-services beside it, as `--service local`
    wants it. The program is the one of the pinned catalogue."""
    source = Path(env.get("KSCRIPT_CATALOG", "")).parent / SERVICES
    if not env.get("KSCRIPT_CATALOG") or not source.is_file():
        raise ValueError("A sample needs the service: run tools/catalogue.py fetch --services --output DIR "
                         "and set KSCRIPT_CATALOG to the catalogue in DIR")
    folder.mkdir()
    for name, file in ((Path(kscript).name, Path(kscript)), (SERVICES, source)):
        shutil.copyfile(file, folder / name)
        (folder / name).chmod(0o700)
    return str(folder / Path(kscript).name)


def libraries_of(root, others=(), refused=()):
    """The libraries the files below a project import, leaving out the projects
    inside it. A file in `refused` is wrong on purpose and can name a library
    there is not."""
    found = set()
    for path in root.rglob("*.kscript"):
        if path in refused or any(other != root and other in path.parents and root in other.parents for other in others):
            continue
        found.update(re.findall(r"""(?m)^import ["'](kscript/[a-z0-9-]+)["']""", path.read_text(encoding="utf-8")))
    return sorted(found)


def run_cases(kscript, work, path, env, flags):
    """The tests of a file as native reports them, each with its name."""
    done = run([kscript, "test", path, *flags, "--json"], work.parent, env)
    try:
        cases = native_cases(done["out"])
    except (ValueError, KeyError):
        raise ValueError(f"did not run: {(done['out'] + done['err'])[:600]}")
    named = []
    for case in cases:
        name = case.get("about", case["name"])
        # One sentence for every row of `@cases`: `{}` stands for the row.
        row = re.search(r"\[(.*)\]$", case["name"])
        if row:
            name = name.replace("{}", row[1])
        named.append((name, case))
    return named


def test_cases(kscript, work, path, env, reads=()):
    """The tests of a file by name, and how each failing one failed: its code
    and the value it saw, or the message where it saw none. A test in `reads`
    runs again, alone, with `--read` for the folder of its sample."""
    cases = run_cases(kscript, work, path, env, rights_of(work, path))
    for wanted_name in sorted(reads):
        folder = work / Path(path).parts[1]
        if not folder.is_dir():
            raise ValueError(f"{path} is in no sample's folder, so it gets no read")
        before = [case for name, case in cases if name == wanted_name]
        # Choices stand before rights on the command line.
        again = run_cases(kscript, work, path, env,
                          ["--filter", wanted_name, *rights_of(work, path), "--read", str(folder)])
        if len(before) != 1 or [name for name, _ in again] != [wanted_name]:
            raise ValueError(f"{wanted_name}: is not one test of {path}, so it gets no read")
        if before[0]["passed"]:
            raise ValueError(f"{wanted_name}: passes without its read. Take `gives` off it")
        cases = [(name, again[0][1] if name == wanted_name else case) for name, case in cases]
    names, failing = [], {}
    for name, case in cases:
        names.append(name)
        if not case["passed"]:
            said = case.get("diagnostic", {})
            value = next((said[key] for key in ("actual", "left", "message") if said.get(key) is not None), "")
            failing[name] = {"code": said.get("code", ""), "value": str(value).replace(str(work.parent), "<root>")}
    return sorted(names), failing


def reads_of(known):
    """The tests that a difference gives `--read`."""
    return [item["case"] for item in known if item.get("gives") == "read" and item["case"]]


def test_problems(kscript, work, path, sample, failing_as, env, reads=()):
    """What differs in a test file, and how many of its tests ran. `failing_as`
    names the tests that have to fail, each with how, or None for any way."""
    try:
        names, failing = test_cases(kscript, work, path, env, reads)
    except ValueError as error:
        return [str(error)], 0
    problems = []
    wanted_names = sorted(name for name, _ in sample["cases"])
    if names != wanted_names:
        problems.append(f"tests {names}, C# has {wanted_names}")
    written = checks(NATIVE_CHECKS, work.parent / path)
    if written < sample["checks"]:
        problems.append(f"{written} checks, C# has {sample['checks']}")
    problems += [f"{name}: failed" for name in sorted(set(failing) - set(failing_as))]
    problems += [f"{name}: passes now. Close its gap in tests/samples/gaps/"
                 for name in sorted(set(failing_as) - set(failing))]
    problems += [f"{name}: fails as {json.dumps(failing[name], ensure_ascii=False)}, recorded as "
                 f"{json.dumps(how, ensure_ascii=False)}"
                 for name, how in sorted(failing_as.items()) if how and name in failing and failing[name] != how]
    return problems, len(names)


def gapped(known):
    """The tests that have to fail: those of a gap, and those that a decision
    lists with how they fail."""
    return {item["case"]: None for item in known if item["kind"] == "gap" or item.get("fails")}


def set_aside(copy, path, known):
    """Looks past the gaps of a scratch copy, and writes into its test what each
    gap says native prints instead: what still differs is then a difference."""
    look_past(copy, known)
    file = copy.parent / path
    text = file.read_text(encoding="utf-8")
    for item in known:
        # A decided difference is written into the converted test itself.
        for theirs, ours in item.get("instead", []) if item["kind"] == "gap" else []:
            # A text block indents each line of what it holds.
            found = re.compile(r"\n[ \t]*".join(re.escape(line) for line in theirs.split("\n")))
            if not found.search(text):
                raise ValueError(f"{item['id']}: {path} never says {theirs!r}")
            text = found.sub(lambda _: ours, text)
    file.write_text(text, encoding="utf-8", newline="\n")


def wanted(output, known):
    """What native has to print: what C# printed, with the decided differences,
    and with each text that a gap says native prints instead."""
    # Money is translated only for the files that the decision on it lists.
    money = any(item.get("prints") == "money" for item in known)
    want = (expected if money else normalised)(output)
    for item in known:
        for theirs, ours in item.get("instead", []):
            if theirs not in want:
                raise ValueError(f"{item['id']}: C# never printed {theirs!r}")
            want = want.replace(theirs, ours)
    return want


def program_problems(kscript, work, path, sample, env, known):
    """What differs in a program, on the VM and built."""
    file = work.parent / path
    # A program with a grant for the service runs on its local data, fresh each time.
    flags = rights_of(work, path) if DATABASE.search(file.read_text(encoding="utf-8")) else []
    data = project_in(work, path) / ".kscript" / "services"

    def start(command):
        if flags:
            shutil.rmtree(data, ignore_errors=True)
        return run([*command, *flags], file.parent, env)

    results = [("VM", start([kscript, file.name]))]
    # A built program takes no local service, so one with a database runs on the VM only.
    if env.get("KSCRIPT_SAMPLES_VM") != "1" and not flags:
        built = file.parent / ("built.exe" if os.name == "nt" else "built.bin")
        made = run([kscript, "build", file.name, "--out", str(built), "--env", "dev"], file.parent, env, 600)
        results.append(("built", start([str(built)]) if made["code"] == 0 else made))
        built.unlink(missing_ok=True)
    problems = []
    for label, result in results:
        out = result["out"].replace(str(work.parent), "<root>")
        if result["code"] != sample["code"] or normalised(out) != wanted(sample["output"], known):
            problems.append(f"{label}: exit {result['code']}, output differs\n{(out + result['err'])[:600]}")
    return problems


# Another run's locks and half-built programs come and go, so no copy takes them.
PASSING = shutil.ignore_patterns("built.*", ".kscript-*")


def look_past(copy, known):
    for past in sorted({item["past"] for item in known if item.get("past")}):
        for file in (f for f in copy.rglob("*.kscript") if f.is_file() and ".kscript" not in f.parts[:-1]):
            file.write_text(PAST[past](file.read_text(encoding="utf-8")), encoding="utf-8", newline="\n")


def unneeded(kscript, work, path, sample, known, env):
    """The gaps that are looked past but no longer differ: with every other one
    set aside, what is listed under a gap still has to fail."""
    pasts = {item["past"] for item in known if item.get("past")}
    found = []
    for past in sorted(pasts) if len(pasts) > 1 else []:
        with tempfile.TemporaryDirectory(prefix="kscript samples ") as again:
            copy = Path(again).resolve() / "samples"
            shutil.copytree(work, copy, ignore=PASSING)
            look_past(copy, [item for item in known if item.get("past") != past])
            listed = [item for item in known if item.get("past") == past]
            if sample["kind"] == "test":
                set_aside(copy, path, [item for item in known if item.get("past") != past])
                _, failing = test_cases(kscript, copy, path, env, reads_of(known))
                stale = any(item["case"] not in failing for item in listed)
            else:
                stale = not program_problems(kscript, copy, path, sample, env, known)
            if stale:
                found.append(f"{listed[0]['id']} is not needed any more: take this file off its list")
    return found


# A step budget is about twice what the run takes. Divided by this, none may pass.
LOOSEST = 2.5
STEPS = re.compile(r"\bsteps:\s*(\d+)")


def tightened(text):
    """Every step budget of a `test.within(..)`, divided, wherever it stands."""
    for start in reversed([found.end() for found in re.finditer(r"\btest\.within\(", text)]):
        depth, end = 1, start
        while end < len(text) and depth:
            depth += {"(": 1, ")": -1}.get(text[end], 0)
            end += 1
        call = STEPS.sub(lambda found: f"steps: {int(int(found[1]) / LOOSEST)}", text[start:end])
        text = text[:start] + call + text[end:]
    return text


def loose(kscript, work, path, known, env):
    """The tests whose budget is more than LOOSEST times what they take."""
    source = (work.parent / path).read_text(encoding="utf-8")
    # The tests that have a budget, by the name in the `///` line above each.
    timed = {part.split("\n")[0].strip() for part in re.split(r"(?m)^/// ", source)[1:] if tightened(part) != part}
    timed -= {item["case"] for item in known if item.get("fails")}
    if not timed:
        return []
    with tempfile.TemporaryDirectory(prefix="kscript samples ") as again:
        copy = Path(again).resolve() / "samples"
        shutil.copytree(work, copy, ignore=PASSING)
        set_aside(copy, path, known)
        test = copy.parent / path
        test.write_text(tightened(test.read_text(encoding="utf-8")), encoding="utf-8", newline="\n")
        _, failing = test_cases(kscript, copy, path, env, reads_of(known))
    over = {name for name, how in failing.items() if how["code"] == "KS_THROW"}
    return [f"{name}: its step budget is more than {LOOSEST} times what it takes" for name in sorted(timed - over)]


def test_file(kscript, work, path, sample, known, env):
    """A test file as it is, where each test of a gap has to fail, and then in a
    copy past its gaps, where only a test that names how it fails may."""
    reads = reads_of(known)
    problems, ran = test_problems(kscript, work, path, sample, gapped(known), env, reads)
    if gapped(known):
        with tempfile.TemporaryDirectory(prefix="kscript samples ") as again:
            copy = Path(again).resolve() / "samples"
            shutil.copytree(work, copy, ignore=PASSING)
            set_aside(copy, path, known)
            exact = {item["case"]: item["fails"] for item in known if item.get("fails")}
            more, _ = test_problems(kscript, copy, path, sample, exact, env, reads)
            problems += [f"past its gap: {problem}" for problem in more]
    problems += unneeded(kscript, work, path, sample, known, env)
    return (problems or loose(kscript, work, path, known, env)), ran


def compare(kscript, work, path, sample, known, recorded, env):
    """What is wrong with one converted sample, and what of it was run."""
    file = work.parent / path
    # A program that C# checks and that then fails is run, not only checked.
    if sample["kind"] == "file" or (sample["kind"] == "program" and "errors" in sample):
        done = run([kscript, "check", file.name, "--json"], file.parent, env)
        try:
            ours = native_errors(work, file.parent, done["out"])
        except (ValueError, KeyError):
            return [f"did not check: {(done['out'] + done['err'])[:600]}"], {"checked": 1}
        problems = refusal_problems(sample.get("errors", []), ours, recorded, known)
        if not ours and done["code"] != 0:
            problems.append(f"check exits {done['code']} and names no error: {done['err'][:600]}")
        return problems, {"checked": 1}
    if sample["kind"] == "test":
        problems, ran = test_file(kscript, work, path, sample, known, env)
        return problems, {"tests": ran}
    problems = program_problems(kscript, work, path, sample, env, known)
    # A gap that says what native prints instead is compared exactly, so it
    # hides nothing else.
    if any(item["kind"] == "gap" and "instead" not in item for item in known):
        problems = [] if problems else ["is the same now. Close its gap in tests/samples/gaps/"]
    if any(item.get("past") for item in known):
        with tempfile.TemporaryDirectory(prefix="kscript samples ") as again:
            copy = Path(again).resolve() / "samples"
            shutil.copytree(work, copy, ignore=PASSING)
            look_past(copy, known)
            problems += [f"past its gap: {problem}"
                         for problem in program_problems(kscript, copy, path, sample, env, known)]
    return problems + unneeded(kscript, work, path, sample, known, env), {"programs": 1}


def allow_handlers(kscript, project, library, env):
    """Writes the right into the scratch manifest and locks the project again."""
    manifest = project / "kscript.json"
    found = json.loads(manifest.read_text(encoding="utf-8"))
    found["dependencies"][library]["handlers"] = True
    manifest.write_text(json.dumps(found, indent=2) + "\n", encoding="utf-8")
    entry = found.get("main", "main.kscript")
    for command in (["lib", "get"], ["lock", entry]):
        done = run([kscript, *command], project, env, 300)
        if done["code"] != 0:
            raise ValueError(f"{' '.join(command)}: {done['out'] + done['err']}")


def native(kscript, root=ROOT):
    """Runs every converted sample and compares. What has a gap has to fail or
    differ: when it no longer does, its gap is to be closed."""
    csharp = load("csharp.json", root / "tests/samples")["samples"]
    differences = gaps(differences_of(root / "tests/samples/gaps"))
    recorded = refused_of(root / "tests/samples/refused")
    failed, counted = [], {"tests": 0, "programs": 0, "checked": 0}
    stale = sorted(path for path in recorded if not (root / "examples" / path).is_file())
    failed += [f"{path}: recorded as refused, and not converted" for path in stale]
    env = dict(os.environ, NO_COLOR="1")
    with tempfile.TemporaryDirectory(prefix="kscript samples ") as temporary:
        work = Path(temporary).resolve() / "samples"
        shutil.copytree(root / "examples/samples", work)
        projects = projects_of(work)
        refused = {work.parent / path for path, sample in csharp.items() if not sample["passes"]}
        for project in projects:
            needed = set(libraries_of(project, projects, refused))
            for library in libraries_of(project, projects):
                allow = [word for grant in GRANTED.get(library, "").split() for word in ("--allow", grant)]
                added = run([kscript, "lib", "add", library, *allow], project, env, 300)
                # A file that C# refuses can name a library there is not, on purpose.
                if added["code"] != 0 and library in needed:
                    raise ValueError(f"lib add {library}: {added['out'] + added['err']}")
            handled = HANDLERS.get("samples/" + project.relative_to(work).as_posix())
            if handled:
                allow_handlers(kscript, project, handled, env)
        if any(needs_service(project) for project in projects):
            kscript = with_services(kscript, work.parent / "bin", env)
        failed += added_problems(kscript, work, added_of(root / "tests/samples/gaps"), env,
                                 wrong_of(root / "tests/samples/gaps"))
        converted = [(path, sample) for path, sample in sorted(csharp.items()) if (work.parent / path).is_file()]
        # Each keeps to its own program file or a copy, so they run side by side.
        with ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
            done = pool.map(lambda entry: compare(kscript, work, entry[0], entry[1], differences.get(entry[0], []),
                                                  recorded.get(entry[0], []), env), converted)
            for (path, _), (problems, ran) in zip(converted, done):
                for name, count in ran.items():
                    counted[name] += count
                if problems:
                    rows = sorted({item["id"] for item in differences.get(path, [])})
                    named = [f"rows: {', '.join(rows)}"] if rows else []
                    failed.append(f"{path}:\n  " + "\n  ".join(problems + named))
    for line in failed:
        print(line)
    print(f"{counted['tests']} tests and {counted['programs']} programs run, {counted['checked']} other files checked, "
          f"{len(failed)} files not as recorded")
    return 1 if failed else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("baseline", "inventory", "native"))
    parser.add_argument("--original", type=Path, help="a checkout of orimovo/kscript")
    parser.add_argument("--reference", help="the C# kscript")
    parser.add_argument("--kscript", help="the native kscript")
    parser.add_argument("--check", action="store_true", help="print nothing, only fail where the rows are not consistent")
    args = parser.parse_args(argv)
    if args.command == "baseline":
        if not args.original or not args.reference:
            parser.error("baseline needs --original and --reference")
        head = subprocess.check_output(["git", "-C", str(args.original), "rev-parse", "HEAD"], text=True)
        if not head.startswith(REVISION):
            parser.error(f"--original is not at {REVISION}")
        found = baseline(args.original.resolve(), str(Path(args.reference).resolve()))
        text = json.dumps(found, indent=1, ensure_ascii=False) + "\n"
        (RECORD / "csharp.json").write_text(text, encoding="utf-8", newline="\n")
        return 0
    if args.command == "native":
        if not args.kscript:
            parser.error("native needs --kscript")
        return native(str(Path(args.kscript).resolve()))
    # Building the table is the check: it raises for a row that does not fit.
    text = inventory()
    if not args.check:
        sys.stdout.reconfigure(encoding="utf-8", newline="\n")
        print(text, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
