"""Linux GNU time high-water RSS, measured separately from first-build times."""
import argparse
import json
from pathlib import Path
import tempfile

import compare


def measure(cli, samples):
    if samples < 1:
        raise ValueError("Specify a positive sample count")
    digest = compare.agent.typed.digest(cli)
    peaks = {}
    with tempfile.TemporaryDirectory(prefix="ks-compiler-memory-") as folder:
        for i, name in enumerate(compare.agent.ANSWERS):
            expected, files = compare.fixture(name)
            row = peaks[name] = {key: [] for key in compare.PAIR}
            for index in range(samples):
                source = Path(folder) / name / str(index)
                source.mkdir(parents=True)
                compare.write(source, files)
                for engine in compare.PAIR[::1 if (index + i) % 2 == 0 else -1]:
                    output = source / engine
                    usage = source / (engine + ".rss")
                    command = ([*compare.GO, output, source / "main.go"] if engine == "go" else
                               [cli, "build", source / "main.kscript", "--out", output,
                                "--fast", "--target", "x86_64-unknown-linux-musl"])
                    _, reply = compare.peers.execute(["/usr/bin/time", "-o", usage, "-f", "%M", *command])
                    if engine == "kscript":
                        compare.check_reply(reply, output)
                    compare.peers.measure([output], engine, expected)
                    value = int(usage.read_text())
                    if value <= 0:
                        raise ValueError("Missing peak RSS")
                    row[engine].append(value)
    if digest != compare.agent.typed.digest(cli):
        raise ValueError("Compiler changed during measurement")
    return {"compiler_sha256": digest, "go": compare.peers.execute(["go", "version"])[1].decode().strip(),
            "metric": "GNU time %M in KiB, maximum process RSS, not summed across the process tree",
            "first_build_peak_kib": peaks}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kscript", required=True, type=Path)
    parser.add_argument("--samples", type=int, default=5)
    args = parser.parse_args()
    print(json.dumps(measure(args.kscript.resolve(strict=True), args.samples), indent=2))
