# Independent platform archives

Milestone 0, mandatory queue tests. Scurry Preflight prepares both nextest feature sets on all three hosted platforms. Only Windows host and default suites use the standalone restore step. A verified hit there skips the Cargo dependency restore and the archive build. All checks of the compiler wrapper, consumer layouts and test results still run.

Each platform releases default workers independently. The offline catalogue checks use two Linux and three macOS workers, reducing the full run by five jobs. Starter upgrades stay on Linux shard one. Compare the 6 Linux, 7 macOS and 7 Windows default partitions with the [source run](https://github.com/orimovo/kscript-lang/actions/runs/52155928296) using the full per-platform inventory and total runner minutes, including the six PR builds. Measure queue delay separately. Hosted hits and timing remain unverified.

Run `actionlint`, `python3 -B -m unittest tools.test_archives` and `python3 -B tools/check.py`. The archive regressions cover independent job dependencies, partition counts, build settings, suite-specific keys and matching producer commands.
