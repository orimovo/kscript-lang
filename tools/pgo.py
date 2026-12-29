"""Build the production command with profile-guided optimisation (docs/performance.md).

Three steps on one machine: build the command so that it counts what it executes, run it on the
programs in TRAINING, and build it again with those counts. The only input is files of this
checkout. No profile is kept, downloaded or taken from a cache.

It needs llvm-profdata of the pinned toolchain: `rustup component add llvm-tools`.
usage: python3 -B tools/pgo.py --target TARGET [--target-dir DIR]"""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
# Programs of this repository that need no grant. The timed budgets use examples/bench and
# benchmarks/types, so those are left out: the budgets then measure what training did not see.
TRAINING = (
    "examples/language.kscript",
    "examples/refinements.kscript",
    "examples/function-types.kscript",
    "examples/email.kscript",
    "examples/helpers.kscript",
    "examples/blocks/main.kscript",
    "examples/blocks/model.kscript",
    "examples/exports/main.kscript",
    "examples/issues/main.kscript",
    "examples/mathlib/main.kscript",
    "examples/shop/main.kscript",
    "examples/starter/main.kscript",
    "examples/compatibility/tour.kscript",
    "examples/compatibility/addresses.kscript",
    "examples/compatibility/billing.kscript",
    "examples/compatibility/hex.kscript",
    "examples/compatibility/interpolation.kscript",
    "examples/compatibility/lists.kscript",
    "examples/compatibility/loops.kscript",
    "examples/compatibility/native-values.kscript",
    "examples/compatibility/operators.kscript",
    "examples/compatibility/recursion.kscript",
    "examples/compatibility/text.kscript",
)


def profdata():
    rustc = ["rustc", "--print"]
    sysroot = subprocess.check_output([*rustc, "sysroot"], cwd=ROOT, text=True).strip()
    version = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True)
    host = next(line.removeprefix("host: ") for line in version.splitlines() if line.startswith("host: "))
    tool = Path(sysroot) / "lib/rustlib" / host / "bin/llvm-profdata"
    if not tool.is_file():
        raise SystemExit("Missing llvm-profdata. Run: rustup component add llvm-tools")
    return tool


def cargo(target, directory, flag):
    flags = f"{os.environ.get('RUSTFLAGS', '')} {flag}".strip()
    subprocess.run(["cargo", "build", "--locked", "--release", "--no-default-features", "--bin", "kscript",
                    "--target", target, "--target-dir", str(directory)],
                   cwd=ROOT, env=dict(os.environ, RUSTFLAGS=flags), check=True)


def train(binary, scratch):
    """Run each program once and check it once. Only the counts are kept."""
    env = {"HOME": str(scratch), "LLVM_PROFILE_FILE": str(scratch / "%p.profraw")}
    for program in TRAINING:
        for command in ("check", "run"):
            subprocess.run([binary, command, program], cwd=ROOT, env=env, check=True, timeout=30,
                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)


def build(target, directory):
    """Leave the optimised command in DIRECTORY/TARGET/release."""
    tool = profdata()
    directory = Path(directory).resolve()
    # Beside the build, so that one job does not see another's profile.
    work = directory / "pgo"
    if any(c.isspace() for c in str(work)):
        raise SystemExit("The build folder must have no spaces: RUSTFLAGS is split at them")
    work.mkdir(parents=True, exist_ok=True)
    cargo(target, work / "count", "-Cprofile-generate")
    with tempfile.TemporaryDirectory(prefix="kscript-pgo-") as temporary:
        scratch = Path(temporary)
        train(work / "count" / target / "release/kscript", scratch)
        merged = scratch / "merged"
        counts = sorted(scratch.glob("*.profraw"))
        subprocess.run([tool, "merge", "--sparse", "-o", merged, *counts], check=True, timeout=60)
        # Named by its contents, so Cargo builds again when the counts differ.
        data = merged.read_bytes()
        profile = work / f"{hashlib.sha256(data).hexdigest()}.profdata"
        profile.write_bytes(data)
    cargo(target, directory, f"-Cprofile-use={profile}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True)
    parser.add_argument("--target-dir", type=Path, default=ROOT / "target")
    args = parser.parse_args()
    build(args.target, args.target_dir)


if __name__ == "__main__":
    main()
