Scurry runners use the moving latest tag for published beta and stable releases. Other action pins and artifact checks are unchanged. Run actionlint and python3 -B tools/check.py. Verify the resolved Scurry revision in the job setup log after each release.

The local ci-profile composite action now uses the same channel. Run python3 -B -m unittest tools.test_ci_profile to check nested actions and workflows together.
