# Setup refuses to replace a running service

28 December 2026. After the direct upgrade was fixed, one case was left on
Windows: the installer downloads another `kscript-services` while the installed
one runs. Setup could move the old folder aside, could not delete the running
program, and left `.kscript-setup`, which stops the next setup. It now looks
before it moves anything and says to stop the site. The same program as the
installed one stays in place and keeps running.

Checked on Linux: the setup tests and a type check of the Windows build. The
new test runs on Windows only.
