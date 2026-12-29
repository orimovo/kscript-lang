# A simpler lock, file host and installers

Decided by the owner on 29 December, for release 0.22.1. KScript has no users yet. What is no longer guaranteed is in [the security chapter](../docs/security.md#what-the-lock-and-the-file-host-no-longer-guarantee).

| Change | Now | Test |
| --- | --- | --- |
| Lock | The digest of `kscript.json` and the version and digests of each loaded package file. A run without `--locked` writes it ([rules](../docs/packages.md#one-lock-for-a-project)) | `project_locks`, `packages` |
| File host | A file with a second name is a file, and there is no 50 ms rule. `--public` and a `routes.file` answer still refuse one | `disk::tests::a_file_with_a_second_name_is_a_file`, `files::tests::a_file_with_a_second_name_is_not_served` |
| Kept for concurrent writes | New files and replacements take their name in one step, a name that is taken is never written over, a placeholder holds it where the disk needs one, an open file must still have the name of the call, a call looks again for a second, and on Windows movers and deleters take turns | `disk::tests` |
| Installers | curl only. `install.ps1` starts the `curl.exe` of Windows | `downloads`, `tests/installer/powershell.py` |
| `--permit` | `tests.json` has no digest in `kscript.dev.lock` | `test_permit::a_changed_file_is_taken_as_it_is` |

Gaps:

- An old lock with a `permit` entry is one of an old form: `--locked` refuses it and a run writes it again.
- The editor no longer reads a program in a folder because the lock names it. It reads it when it is open, imported or a test.
- `kscript lock` keeps what only another program loads while the file is there.
- `install.ps1` ran under PowerShell 7 on Linux only. Its Windows options have not run.
