# Publish compares file digests

Each package job outputs the SHA-256 of the files it built. `publish` requires the downloaded files to match them, with nothing besides, before it publishes.

Checks: `python3 -B tools/check.py`; the comparison run by hand on two files and a changed one. Not run: the release workflow.
