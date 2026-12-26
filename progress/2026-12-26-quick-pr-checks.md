# Quick checks before the full merge queue run

The preliminary run tests the Linux unit suite, CLI, diagnostics and directly matched integration modules. It cannot report the full verdict. A policy change runs both workflows for the transition. Queue branch pushes run every platform, the site and all four ecosystem parts. The queue requires a successful full run and handles one candidate at a time.

The local macOS archive trial matched all four default, four offline and four host partitions by test name. Use `python3 -B tools/check.py`, `actionlint` on the changed workflows and `mergify config validate`. Compare hosted nextest names including repetitions per platform and suite, check the six soak jobs, all ecosystem commands and both stage durations. The PR records the results. A live queue merge and warm main caches are separate checks after rollout.
