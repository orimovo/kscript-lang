"""Compare two symbolized Linux release binaries using Cachegrind instruction counts."""

import argparse
from collections import Counter
import html
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from performance import EXPECTED, ROOT, fixture

LIMIT_PERCENT = 10
NOISE_FLOOR = 10_000
MAX_FILE_BYTES = 16 * 1024 * 1024


def parse_profile(path):
    """Accept only the Ir-only format we request. Reconcile every function with the total."""
    if not path.is_file() or path.stat().st_size > MAX_FILE_BYTES:
        raise ValueError("missing or oversized Cachegrind file")
    counts = Counter()
    with path.open(encoding="utf-8") as lines:
        command = next((line for line in lines if not line.startswith("desc:")), "")
        if not command.startswith("cmd: ") or next(lines, "").split() != ["events:", "Ir"]:
            raise ValueError("missing Cachegrind command or Ir header")
        have_file = False
        function = None
        for line in lines:
            line = line.rstrip()
            if line.startswith("fl=") and line[3:]:
                have_file = True
                function = None
            elif line.startswith("fn=") and have_file and line[3:]:
                function = line[3:]
            elif function and re.fullmatch(r"[0-9]+\s+[0-9]{1,20}", line):
                counts[function] += int(line.split()[1])
            elif match := re.fullmatch(r"summary:\s+([0-9]{1,20})", line):
                total = int(match[1])
                if total > 0 and total == sum(counts.values()) and not next(lines, ""):
                    return counts
                raise ValueError("invalid Cachegrind instruction total")
            else:
                raise ValueError("invalid Cachegrind record")
    raise ValueError("missing Cachegrind summary")


def limit_output():
    # Bound each file written by Valgrind and the CLI, including stdout and stderr.
    import resource
    resource.setrlimit(resource.RLIMIT_FSIZE, (MAX_FILE_BYTES, MAX_FILE_BYTES))


def unique_fields(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate JSON field")
    return result


# Output the base binary printed before an intentional change to the language.
# Only the base run accepts it; the candidate must print EXPECTED exactly.
PREVIOUS = {"mixed": "9999: @joan Joan@example.com 5m GBP 19.50 [1, 2, 3] ✓\n"}


def measure(binary, mode, case, raw, base=False):
    raw.unlink(missing_ok=True)  # Never reuse an old profile after a failed launch.
    command = ["valgrind", "--command-line-only=yes", "--tool=cachegrind",
               "--cache-sim=no", "--branch-sim=no", f"--cachegrind-out-file={raw}",
               binary, mode, fixture(case), "--json"]
    env = {k: os.environ[k] for k in ("PATH", "VALGRIND_LIB", "TMPDIR") if k in os.environ}
    log_path = raw.with_suffix(".log")
    log_path.unlink(missing_ok=True)
    with tempfile.TemporaryFile() as output, log_path.open("xb") as log:
        subprocess.run(command, cwd=ROOT, stdin=subprocess.DEVNULL, stdout=output, stderr=log,
                       env=env, timeout=60, check=True, preexec_fn=limit_output)
        output.seek(0)
        data = output.read(4097)
    outputs = [EXPECTED[case], *([PREVIOUS[case]] if base and case in PREVIOUS else [])]
    accepted = [{"diagnostics": []}] if mode == "check" else [
        {"output": text.removesuffix("\n")} for text in outputs]
    try:
        result = json.loads(data, object_pairs_hook=unique_fields) if len(data) <= 4096 else None
    except (ValueError, RecursionError):
        result = None
    if (result not in [{"schemaVersion": 1, "result": expected} for expected in accepted]
            or type(result["schemaVersion"]) is not int):
        raise ValueError("missing or incorrect KScript JSON result")
    return parse_profile(raw)


def compare(mode, case, base, candidate):
    before, after = sum(base.values()), sum(candidate.values())
    delta = after - before
    # Include the largest increase even if the function is outside the top three.
    names = [name for name, _ in candidate.most_common(3)]
    increases = candidate - base
    if increases:
        largest = increases.most_common(1)[0][0]
        if largest not in names:
            names.append(largest)
    return {
        "workload": f"{mode} {case}", "fixture": fixture(case),
        "base": before, "candidate": after, "delta": delta, "percent": 100 * delta / before,
        "failed": delta > NOISE_FLOOR and 100 * delta > LIMIT_PERCENT * before,
        "hotspots": [{"function": name, "base": base[name], "candidate": candidate[name],
                      "delta": candidate[name] - base[name]} for name in names],
    }


def markdown(report):
    rows = ["### KScript Cachegrind profiles", "",
            "Ir counts include startup and compilation. A workload fails if the increase "
            f"exceeds both {LIMIT_PERCENT}% and {NOISE_FLOOR:,} instructions.", "",
            "| Workload | Base Ir | Candidate Ir | Change in Ir | Change | Result |",
            "| --- | ---: | ---: | ---: | ---: | --- |"]
    functions = ["", "#### Hottest candidate functions and largest increase", "",
                 "| Workload | Function | Candidate Ir | Change in Ir |",
                 "| --- | --- | ---: | ---: |"]
    for row in report["workloads"]:
        label = row["workload"]
        rows.append(f"| {label} | {row['base']:,} | {row['candidate']:,} | {row['delta']:+,} | "
                    f"{row['percent']:+.2f}% | {'FAIL' if row['failed'] else 'pass'} |")
        for item in row["hotspots"]:
            # Keep symbol names from breaking the code span, table or Actions log.
            name = re.sub(r"[^a-zA-Z0-9_:., ()?+<>&-]", "?", item["function"][:120])
            name = "unattributed" if name == "???" else html.escape(name)
            functions.append(f"| {label} | <code>{name}</code> | {item['candidate']:,} | {item['delta']:+,} |")
    if report["errors"]:
        rows.extend(["", *[f"- **FAIL** {error}" for error in report["errors"]]])
    if report["workloads"]:
        rows.extend(functions)
        worst = max(report["workloads"], key=lambda row: (row["failed"], abs(row["percent"])))
        case = worst["workload"].replace(" ", "-")
        rows.extend(["", f"Inspect {worst['workload']} in the artifact with "
                     f"`cg_annotate --diff base-{case}.cachegrind candidate-{case}.cachegrind`."])
    if report["errors"]:
        rows.extend(["", "See the matching `.log` file for launch errors."])
    return "\n".join(rows) + "\n"


def profile(base, candidate, out):
    out.mkdir(parents=True, exist_ok=True)
    report = {"event": "Ir", "limit_percent": LIMIT_PERCENT, "noise_floor": NOISE_FLOOR,
              "workloads": [], "errors": []}
    for mode in ("check", "run"):
        for case in ("mixed", "types"):
            samples = []
            for role, binary in (("base", base), ("candidate", candidate)):
                stem = f"{role}-{mode}-{case}"
                try:
                    samples.append(measure(binary.resolve(), mode, case, out / f"{stem}.cachegrind",
                                           base=role == "base"))
                except (OSError, subprocess.SubprocessError, ValueError) as exc:
                    reason = str(exc) if type(exc) is ValueError else type(exc).__name__
                    report["errors"].append(f"{stem} — {reason}")
                    break
            else:
                report["workloads"].append(compare(mode, case, *samples))
    summary = markdown(report)
    (out / "profile.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    (out / "profile.md").write_text(summary, encoding="utf-8")
    print(summary)
    if os.getenv("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as file:
            file.write(summary)
    return bool(report["errors"]) or any(row["failed"] for row in report["workloads"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=Path("target/pr-profile"))
    args = parser.parse_args()
    sys.exit(profile(args.base, args.candidate, args.out.resolve()))
