# Shorter compatibility and native application checks

Milestone 0, mandatory queue checks. In [the baseline run](https://github.com/orimovo/kscript-lang/actions/runs/52148706085), the two Linux rest lanes spent 269 and 273 seconds in the library lists. Native application builds took 175 seconds together before the first grants check.

- Split the queues and rest lists across three lanes each. The other two lists retain two lanes each. Moved scripts still have a default lane. Keep the Redis launcher and its script together.
- Give each native application a runner. The unsplit local command and database job still run every application. Compare the union of native entry names and checks with the baseline.
- Avoid link-time optimisation for Apple Silicon CI developer binaries and the macOS host test CLI. Keep the candidate, release, production and performance profiles unchanged. Keep thin LTO on Linux and Windows. [The first queue run](https://github.com/orimovo/kscript-lang/actions/runs/52151372680/job/161264434954) rejected the Linux developer installer without LTO at the 32 MiB bootstrap limit. Recheck the unchanged installer tests with the previous size profile.

Run `python3 -B -m unittest tools.test_ecosystem` (34 passed) and `python3 -B tools/check.py`. Check the ten Linux compatibility jobs and both native applications in the merge queue before accepting a timing improvement. Local checks do not measure runner time.
