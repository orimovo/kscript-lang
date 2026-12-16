"""Interleave two fast developer CLIs on the same validated Linux fixtures."""
import argparse
import json
from pathlib import Path
import tempfile

import compare


def workload(root, name, tools, builds, samples):
    expected, files = compare.fixture(name)
    timings = {key: [] for key in tools}
    apps = {}
    for i in range(builds):
        directory = root / f"{name}-{i}"
        directory.mkdir()
        compare.write(directory, files)
        for key in list(tools)[::1 if i % 2 == 0 else -1]:
            binary = directory / key
            timings[key].append(compare.build(directory, binary, tools[key],
                                               ["--fast", "--target", "x86_64-unknown-linux-musl"]))
            compare.peers.measure([binary], key, expected)
            apps[key] = binary
    return dict(expected=expected, fixture_sha256=compare.hashes(files), first_ns=timings,
                **compare.executions([(expected, apps)], samples, root / "rss"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("reference", type=Path)
    args = parser.parse_args()
    tools = {k: v.resolve(strict=True) for k, v in vars(args).items()}

    def identity():
        return {k: compare.agent.typed.digest(path) for k, path in tools.items()}

    original = identity()
    with tempfile.TemporaryDirectory() as folder:
        cases = {name: workload(Path(folder), name, tools, 20, 100)
                 for name in compare.agent.ANSWERS}
    if original != identity():
        raise ValueError("Compiler changed during measurement")
    print(json.dumps(dict(compilers=original, workloads=cases)))
