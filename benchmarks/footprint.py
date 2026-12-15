"""Measure peak RSS and stripped application sizes separately from process timings."""
import argparse
import json
from pathlib import Path
import platform
import statistics
import tempfile

import agent


def sample(commands, expected, samples, output):
    series = {name: [] for name in commands}
    names = tuple(series)
    for r in range(samples):
        for index in range(len(names)):
            name = names[(r + index) % len(names)]
            # GNU time measures its own child. Do not include the Python driver.
            output.unlink(missing_ok=True)
            agent.peers.measure(["/usr/bin/time", "-f", "%M", "-o", output, *commands[name]],
                                name, expected)
            value = output.read_text(encoding="ascii").strip()
            if not value.isdecimal() or int(value) <= 0:
                raise ValueError(f"Invalid peak RSS for {name}")
            series[name].append(int(value))
    return {k: {"median": statistics.median(v), "max": max(v), "samples": v}
            for k, v in series.items()}


def measure(cli, samples, target=None):
    if samples < 1:
        raise ValueError("Expected at least one sample")
    version = agent.typed.digest(cli)
    workloads = {}
    cases = dict(agent.FIXTURES)
    cases["types"] = (agent.typed.ANSWER, {
        ext: (agent.typed.HERE / f"main.{ext}").read_text(encoding="utf-8")
        for ext in ("go", "php", "kscript")
    })
    with tempfile.TemporaryDirectory(prefix="kscript-footprint-") as directory:
        root = Path(directory)
        for name, (expected, sources) in cases.items():
            folder = root / name
            folder.mkdir()
            for ext, source in sources.items():
                (folder / f"main.{ext}").write_text(source, encoding="utf-8")
            go, native = folder / "go-app", folder / "kscript-app"
            script = folder / "main.kscript"
            agent.peers.execute(["go", "build", "-ldflags=-s -w", "-o", go, folder / "main.go"])
            agent.peers.execute([cli, "build", script, "--out", native, *agent.peers.target_args(target)])
            commands = {"go": [go], "php": ["php", "-n", folder / "main.php"],
                        "kscript_vm": [cli, "run", script], "kscript_native": [native]}
            workloads[name] = {
                "peak_kib": sample(commands, expected, samples, root / "rss"),
                "stripped_bytes": {"go": go.stat().st_size, "kscript_native": native.stat().st_size},
                "expected": expected,
            }
    if agent.typed.digest(cli) != version:
        raise ValueError("KScript binary changed during the run")
    return {"host": platform.platform(), "app_target": target or "host", "kscript_sha256": version, "cli_bytes": cli.stat().st_size,
            "workloads": workloads, "samples": samples}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", type=Path, default=agent.ROOT / "target/release/kscript")
    parser.add_argument("--samples", type=int, default=30)
    agent.peers.add_target(parser)
    args = parser.parse_args()
    print(json.dumps(measure(args.kscript.resolve(strict=True), args.samples, args.target), indent=2))
