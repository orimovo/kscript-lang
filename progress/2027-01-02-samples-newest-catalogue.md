# The samples run with the newest libraries

The Catalogue compatibility workflow has a `samples` job: it runs the converted samples on the VM with the newest `catalog/*` release and its service. A gap that the release closed shows that day, and the run summary names each file with its rows. The libraries are published without this run, and a release of the compiler, which tests the pinned catalogue only, does not run it.

A failure opens or updates the catalogue compatibility issue, as any other job of that run does.

Checks: `python3 -B tools/check.py` on Linux. Not checked: the job on a runner, which runs only from `main` or by hand.
