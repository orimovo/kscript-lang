# The repository is named once in each program

`install.ps1`, `src/update.sh`, the releases page and the deployment note each name this repository once, as the other tools already did. The docs workflow asks for `github.repository_id` in place of the name. An unused `download` constant of the releases page is gone.

Checked on Linux x64: `tools/check.py`, the site checked against its lock, the deploy, update and release tests of the Rust tests, and that `update.sh` asks for the same addresses as before. Two `library_copy` unit tests fail on this machine with and without the change.

Not checked: the installer smoke tests, which need a `dist`, and the PowerShell installer. Full CI runs both.
