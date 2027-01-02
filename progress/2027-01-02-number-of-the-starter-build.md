# Number the build that the starters of the last release move to

The newest library catalogue says `>0.24.1` when a library needs what main has and 0.24.1 lacks, here a constant inside a function in `kscript/terminal`. main has the number 0.24.1 until the next release is cut, so the build in `tools/starter_upgrade.py` refused those libraries, kept the old ones and did not compile them. Every run failed there from catalog/1423.1 on.

`starter_upgrade.py --number` gives the checkout the number after the last release before that build. A checkout with a number of its own, as the next release has, keeps it, so the release itself is checked as it is.

The build of `fresh-install.yml` is numbered the same way: with catalog/1430.1 pinned, its project was refused the libraries it had just installed.

Check: the three starters that failed in CI, and the other three, move with this on Linux x64 against catalog/1423.1. `python3 -B -m unittest test_starter_upgrade` in `tools`.
