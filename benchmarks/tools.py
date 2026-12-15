"""Compare Linux toolchain profiles and the programs they emit from the same source."""
import argparse
import hashlib
import json
from pathlib import Path
import statistics
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from performance import execute, fixture, peak_kib


def inspect(path):
    data = path.read_bytes()
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def compare(prod, dev, directory):
    runs = {}
    report = {}
    for name, cli in [("prod", prod), ("dev", dev)]:
        context = json.loads(execute([cli, "context", "--env", "prod"]))["result"]
        tools = context["toolLibraries"]
        if (tools["kscript/mcp"]["linked"] is not (name == "dev")
                or tools["kscript/fmt"]["dispatch"] is not (name == "dev")):
            raise ValueError("Expected production and full developer builds in that order")
        app = directory / name
        execute([cli, "build", fixture("types"), "--out", app, "--env", "prod"], timeout=90)
        runs[name] = {"vm": cli, "native": app}
        report[name] = {"cli": inspect(cli), "app": inspect(app)}
        if name == "dev":
            report[name]["formatter"] = inspect(cli.with_name("kscript-fmt"))
        report[name]["peak_kib"] = {"vm": [], "native": []}
    for i in range(20):
        for name in (list(runs) if i % 2 == 0 else reversed(runs)):
            for backend, binary in runs[name].items():
                report[name]["peak_kib"][backend].append(peak_kib(binary, "types", backend))
    for data in report.values():
        data["median_kib"] = {key: statistics.median(raw) for key, raw in data["peak_kib"].items()}
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("prod", type=Path)
    parser.add_argument("dev", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(compare(args.prod.resolve(), args.dev.resolve(), Path(tmp)), indent=2))
