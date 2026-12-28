# update --force (15-176)

- `kscript update --force` installs the release in use again when none is newer, through the same verified setup download.
- Setup takes the installed release over itself only with `--again`. Without it the refusal is as before, and an older setup is always refused. Releases built before this do not know the flag, so it works from the first one that has it.
- For security review: the new setup flag.

Checks: see the PR. Not run: a reinstall through a published release, and Windows.
