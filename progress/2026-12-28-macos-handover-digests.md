# The macOS binaries are compared before they are packaged

`macos-binaries` outputs the SHA-256 of each file it built, and `package-macos` requires its download to match, with nothing besides. The same check `publish` does.

Checks: `python3 -B tools/check.py`; the two commands run by hand. Not run: the release workflow.
