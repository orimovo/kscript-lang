# Which release has the job time limit

The guide and the parity row named the release after 0.18.0. v0.19.0 was tagged before the time limit was merged, so both now say after 0.19.0. The guide no longer asks for a `kscript/queue` version, which the library change does not release.

Checked by comparing the merge commits with the v0.19.0 tag, and with `python3 -B tools/check.py`.
