# Service setup and compatibility checks

Milestone 0. [Full run 52163113557](https://github.com/orimovo/kscript-lang/actions/runs/52163113557) spent 181 s before its first mail check. Mail checks took 44 s and rooms took 42 s. The default queue lane spent 55 s on scheduling and 18 s on other checks. Prepare Redis in a separate cached step, report time to the first check and give rooms and scheduling independent stores. Keep unknown scripts on their default lane and preserve the Redis launcher, command arguments and retry rules.

Local verification passed with `python3 -B -m unittest tools.test_ecosystem` (37 tests) and `actionlint .github/workflows/compatibility.yml`. Compare the Linux service invocations and setup times on hosted CI. The original logs do not identify how much of startup belonged to APT.
