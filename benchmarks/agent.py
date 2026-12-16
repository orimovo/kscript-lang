"""Compare fresh, verified processes and request an investigation for every loss."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import statistics
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from benchmarks.peers import run as peers
from benchmarks.types import run as typed


# Extract the middle ASCII field, check each value and consume its length.
# Both delimiters are present in every record. All three loops make two cuts.
TEXT = ("350000", {
    "kscript": """let lines = ["task|ok|73", "job|retry|81"]
let expected = ["ok", "retry"]
var total = 0
for i in 0..100000 {
    let index = i % 2
    let field = lines[index]->after("|")->before("|")
    if field != expected[index] => throw Benchmark "Unexpected field"
    total += field.length
}
echo total
""",
    "go": """package main
import ("fmt"; "strings")
func main() {
    lines := []string{"task|ok|73", "job|retry|81"}
    expected := []string{"ok", "retry"}
    total := 0
    for i := 0; i < 100000; i++ {
        index := i % 2
        _, rest, _ := strings.Cut(lines[index], "|")
        field, _, _ := strings.Cut(rest, "|")
        if field != expected[index] { panic(field) }
        total += len(field)
    }
    fmt.Println(total)
}
""",
    "php": """<?php
$lines = ["task|ok|73", "job|retry|81"];
$expected = ["ok", "retry"];
$total = 0;
for ($i = 0; $i < 100000; ++$i) {
    $index = $i % 2;
    $rest = explode("|", $lines[$index], 2)[1];
    $field = explode("|", $rest, 2)[0];
    if ($field !== $expected[$index]) { throw new RuntimeException($field); }
    $total += strlen($field);
}
echo $total, PHP_EOL;
""",
})

FIXTURES = {name: peers.programs(count) for name, count in peers.CASES.items()}
FIXTURES["text_100000"] = TEXT


def irregular(text):
    # The next input depends on the previous one. This control still does
    # work when a compiler can simplify fixed sums and periodic list reads.
    state, total = 73, 0
    for _ in range(100_000):
        state = (state * 48271) % 2147483647
        total += (2, 5)[state % 2] if text else state
    if text:
        return str(total), {
            "kscript": TEXT[1]["kscript"].replace("var total", "var state = 73\nvar total")
                .replace("let index = i", "state = (state * 48271) % 2147483647\n    let index = state"),
            "go": TEXT[1]["go"].replace("total := 0", "state, total := int64(73), 0")
                .replace("index := i", "state = (state * 48271) % 2147483647\n        index := state"),
            "php": TEXT[1]["php"].replace("$total = 0", "$state = 73;\n$total = 0")
                .replace("$index = $i", "$state = ($state * 48271) % 2147483647;\n    $index = $state"),
        }
    return str(total), {
        "kscript": """var state = 73
var total = 0
for i in 0..100000 {
    state = (state * 48271) % 2147483647
    total += state
}
echo total
""",
        "go": """package main
import "fmt"
func main() {
    state, total := int64(73), int64(0)
    for i := 0; i < 100000; i++ {
        state = (state * 48271) % 2147483647
        total += state
    }
    fmt.Println(total)
}
""",
        "php": """<?php
$state = 73;
$total = 0;
for ($i = 0; $i < 100000; ++$i) {
    $state = ($state * 48271) % 2147483647;
    $total += $state;
}
echo $total, PHP_EOL;
""",
    }


FIXTURES["recurrence"] = irregular(False)
FIXTURES["text_varying"] = irregular(True)
ANSWERS = {name: case[0] for name, case in FIXTURES.items()} | {"types": typed.ANSWER}
ACTIONS = {
    "startup": "Profile process startup and output initialisation.",
    "square_100000": "Profile checked arithmetic and short calls against the startup baseline.",
    "square_1000000": "Profile loop dispatch, integer checks and function frame overhead.",
    "text_100000": "Profile `after` and `before` method dispatch and substring allocation.",
    "types": "Profile handle normalisation, refinement checks and repeated field access.",
    "recurrence": "Profile checked multiply, remainder and dependent integer stores.",
    "text_varying": "Profile text extraction and verification with a changing input index.",
}
CLOSE = ("Match or beat this peer's process median in two independent 30-sample runs "
         "on the same host. Preserve exact outputs, safety checks and release budgets.")


def compare(workloads, samples):
    if type(samples) is not int or samples < 1 or set(workloads) != set(ANSWERS):
        raise ValueError("Expected a positive sample count and the complete workload matrix")
    comparisons, requests = [], []
    for name, expected in ANSWERS.items():
        case = workloads[name]
        series = case["process"]
        engines = set(peers.ENGINES)
        if name == "types":
            # The repeated conversions are KScript-only controls, never peer workloads.
            engines.update({"kscript_vm_repeat", "kscript_native_repeat"})
        if case["expected"] != expected or set(series) != engines:
            raise ValueError(f"Invalid answer or engines for {name}")
        for engine, data in series.items():
            raw = data["raw_ns"]
            if (not isinstance(raw, list) or len(raw) != samples or
                    any(type(ns) is not int or ns <= 0 for ns in raw) or
                    type(data["verified_samples"]) is not int or data != peers.summary(raw)):
                raise ValueError(f"Invalid or unverified timings for {name} {engine}")

        for backend in ("kscript_vm", "kscript_native"):
            for peer in ("go", "php"):
                ours, theirs = series[backend], series[peer]
                a, b = statistics.median(ours["raw_ns"]), statistics.median(theirs["raw_ns"])
                outcome = "loss" if a > b else "win" if a < b else "tie"
                slower = sum(x > y for x, y in zip(ours["raw_ns"], theirs["raw_ns"]))
                row = {
                    "id": f"{name}-{backend}-{peer}", "workload": name,
                    "backend": backend, "peer": peer, "outcome": outcome,
                    "median_ms": ours["median_ms"], "peer_median_ms": theirs["median_ms"],
                    "ratio": a / b, "elapsed_change_pct": 100 * (a - b) / b,
                    "slower_rounds": slower, "samples": samples,
                }
                comparisons.append(row)
                if outcome == "loss":
                    noisy = samples < 30 or 10 * a < 11 * b or 5 * slower < 4 * samples
                    action = ("Repeat under low contention before optimising. " if noisy else "")
                    requests.append(row | {
                        "status": "open", "possible_noise": noisy,
                        "action": action + ACTIONS[name], "close_when": CLOSE,
                    })
    return comparisons, requests


def measure(cli, samples, *, system_php=False, target=None):
    # Ignore machine-specific extensions and preload scripts in the baseline.
    php = ("php",) if system_php else ("php", "-n")
    revision = peers.execute(["git", "rev-parse", "HEAD"])[1].decode().strip()
    dirty = bool(peers.execute(["git", "status", "--porcelain"])[1])
    digest = typed.digest(cli)
    with tempfile.TemporaryDirectory(prefix="kscript-competition-") as directory:
        tmp = Path(directory)
        workloads = peers.benchmark(tmp, cli, samples, FIXTURES, php=php, target=target)
        types = typed.benchmark(tmp, cli, samples, php=php, target=target)
    metadata = types["metadata"]
    if digest != metadata["kscript_sha256"] or digest != typed.digest(cli):
        raise ValueError("KScript binary changed between suites")
    workloads["types"] = types | {"expected": metadata["expected_output"]}
    comparisons, requests = compare(workloads, samples)
    return {
        "app_target": target or "host", "revision": revision, "dirty": dirty, "host": platform.platform(),
        "php_command": list(php),
        "versions": {key: metadata[key] for key in ("python", "go", "php", "rustc")},
        "kscript_sha256": digest, "samples": samples,
        "fixture_sha256": {
            name: {lang: hashlib.sha256(source.encode()).hexdigest()
                   for lang, source in files.items()}
            for name, (_, files) in FIXTURES.items()
        } | {"types": metadata["fixture_sha256"]},
        "workloads": workloads, "comparisons": comparisons, "requests": requests,
    }


def markdown(report):
    def percent(value):
        return f"{value:+,.2f}%" if abs(value) >= 0.01 else f"{value:+.3g}%"

    requests = report["requests"]
    php = " ".join(report["php_command"])
    php_flag = " --system-php" if php == "php" else ""
    target = report.get("app_target", "host")
    build_flags = run_flags = ""
    if target != "host":
        build_flags = f" --target {target}"
        run_flags = f" --kscript target/{target}/release/kscript" + build_flags
    lines = [
        "## KScript process comparisons", "",
        f"Revision `{report['revision']}`" + (" with local changes" if report["dirty"] else ""),
        "",
        f"Each engine ran {report['samples']} checked processes per workload after one preflight. "
        "Go and native KScript were prebuilt. VM times include loading, compilation and JSON. "
        f"PHP runs with `{php}` and includes parsing. Build times and repeated-conversion controls are excluded.",
        "",
        "| Workload | KScript | Peer | Median ms | Peer ms | Elapsed change | Result |",
        "| --- | --- | --- | ---: | ---: | ---: | --- |",
    ]
    for row in report["comparisons"]:
        lines.append(
            f"| {row['workload']} | {row['backend']} | {row['peer']} | {row['median_ms']:.3f} "
            f"| {row['peer_median_ms']:.3f} | {percent(row['elapsed_change_pct'])} | {row['outcome']} |"
        )
    lines.extend(["", f"### Open process median requests ({len(requests)})", ""])
    if requests:
        lines.extend([
            "Flag possible noise for gaps below 10%, fewer than 30 rounds, or fewer than "
            "80% of rounds slower. Every slower median still opens a request.", "",
        ])
        for req in requests:
            noise = " Possible noise." if req["possible_noise"] else ""
            lines.append(
                f"- [ ] `{req['id']}` took {percent(req['elapsed_change_pct'])[1:]} longer "
                f"({req['slower_rounds']}/{req['samples']} rounds slower).{noise} {req['action']}"
            )
        lines.extend(["", "**Closing criteria**", "", CLOSE, ""])
    lines.extend([
        "Raw timings, p95, versions, fixture hashes and requests are in `competition.json`.", "",
        "```sh", "cargo build --locked --release --no-default-features" + build_flags,
        f"python3 -B benchmarks/agent.py --samples {report['samples']}{php_flag}{run_flags}", "```", "",
    ])
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=ROOT / "target/release/kscript")
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--system-php", action="store_true",
                        help="Use the machine's PHP configuration instead of php -n")
    parser.add_argument("--out", type=Path, default=ROOT / "target/competition")
    peers.add_target(parser)
    args = parser.parse_args()
    if args.samples < 1:
        parser.error("--samples must be positive")
    report = measure(args.kscript.resolve(strict=True), args.samples, system_php=args.system_php, target=args.target)
    summary = markdown(report)
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "competition.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    (args.out / "competition.md").write_text(summary, encoding="utf-8")
    print(summary, end="")


if __name__ == "__main__":
    main()
