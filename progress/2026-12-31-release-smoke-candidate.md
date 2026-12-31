# The release smoke test on a release candidate

`release-smoke` stopped 0.24.0-rc.1 before it was published. `tools/fresh_install.py`
served the candidate's catalogue and ran `install.sh` without asking for the
candidate, so the script took the final release's pin and refused the catalogue.

The fresh install and `release_run.py --published` now build the script's command
in one place, which adds `--rc` or `-Rc` when the checkout is a candidate. The
installers are unchanged.

Regression: `python3 -B -m unittest discover -s tools -p test_release_run.py`.
