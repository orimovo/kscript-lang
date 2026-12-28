# Follow-ups to the project files of a local service

After orimovo/kscript-lang#611:

- The docs say that a secret in a file whose name is not hidden can be given.
- `kscript run --plan` shows the image of each service that gets files or
  another start program, as `images`.
- The plan refuses the file names that a run refuses.
- A file is opened by the reader of a granted folder, which follows no link and
  checks what it opened. A file with a second name is now refused too.
- `/run/secrets` itself and `/var/run/secrets` are refused as targets.

`tests/managed_run.rs` covers the plan, the hard link and the targets.
