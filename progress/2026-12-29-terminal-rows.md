# Key press, progress bar, creation time and close reason

Rows 05-007, 05-014, 05-027 and 05-062 work with the released KScript 0.20.0 and `catalog/1262.1` (`kscript/terminal` 0.1.0-rc.7, `kscript/socket` 0.1.0-rc.4, `kscript/io` 0.5.3). Tried on Linux: `terminal.key` with a key typed at a pseudo-terminal and with no terminal, `terminal.progress` at both, `io.created` with `--read .`, and a socket closed with code 4001 and a reason that the client received, from `kscript serve` and a standalone build.

A release archive carries the catalogue it was built with, and `KSCRIPT_CATALOG` is not read beside it. To try a newer catalogue, put its `kscript-libraries-v1.json`, `kscript-registry-v1.json` and `.sig` beside a copy of the program.
