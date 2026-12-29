# Run the two Apple Silicon package targets together

Milestone 0. The [Apple Silicon package job](https://github.com/orimovo/kscript-lang/actions/runs/52562981019/job/162634896438)
spent 148 seconds running 83 checks. The built application finished at
16:25:28 UTC, then the VM finished at 16:26:42.

The package worker now exercises those two targets concurrently. Each
target prepares its own folders, obtains loopback ports from the OS and
collects its own results. The compiler authority and minimal CLI checks
still run once. The combined report compares both targets, and a failure
in either one fails the job. Real deadlines and memory limits are unchanged.
Service comparisons keep their existing order.

Run `cd tools && python3 -B -m unittest test_macos_cross test_compatibility_matrix`
for the six orchestration checks, including an intentional failure on one
target. With the pinned catalogue and both CLI profiles available, run
`python3 -B tests/attacks/attacks.py DEV --catalog CATALOGUE --production PROD --parallel-targets`.
Omit the last flag for serial execution.

Six unit tests passed. On a local arm64 Mac with the verified catalog/1305.1
and release builds from 8f116e3b (optimisation level 1, LTO off, 64 codegen
units, developer features host and fast-build), all 83 checks passed in
87.41 seconds. All target, entry and case names matched the hosted run,
including their counts. Hosted timing still needs confirmation on the same
runner class.
