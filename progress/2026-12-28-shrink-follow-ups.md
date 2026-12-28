# Follow-ups of the smaller web programs and the services

28 December 2026.

- For the release notes: GNU x64 programs that `kscript build` makes now need
  glibc 2.36 (Debian 12, Ubuntu 24.04), as the installation page says.
- A written map compares up to 12 keys without hashing, not 32. In review a
  missed key was slower to find past about 12 short keys. A health request of
  the starter takes 218,909 instructions with 12 here, and 218,813 with 32.
- Every place that showed a long Windows path without `\\?\` now turns a network
  share into `\\server\share\...`, as `script.dir` does.
- Setup says that it replaced `kscript-services` only after it installed.
- Setup waits 2 seconds, not 10, before it says to stop the running site. It
  also refuses to replace a read-only `kscript-services` on Windows, which would
  hide whether it runs. The installer test now replaces one that runs.
