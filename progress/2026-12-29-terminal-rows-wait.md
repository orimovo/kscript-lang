# Four rows wait for a catalogue

Rows 05-007, 05-014, 05-027 and 05-062 are built and merged in kscript-libraries, and stay open. With the released KScript 0.20.0 and `catalog/1262.1`, `terminal.key`, `terminal.progress`, `io.created` and `socket.close(..., reason:)` are all refused by `kscript check`: the catalogue holds `kscript/terminal` 0.1.0-rc.5, `kscript/socket` 0.1.0-rc.3 and `kscript/io` 0.5.2.

With the three packages of kscript-libraries at `b47fbfe` the same release accepted all four. `terminal.key` answered null for input that is no terminal, `terminal.progress` ran, and `io.created` answered with `--read .`. A real key press and a closed socket were not tried. Tick the rows after the next catalogue release.
