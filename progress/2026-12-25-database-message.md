# The database's own message, while developing

Parity row 14-127: a failed migration step said only its code.

| Done | |
| --- | --- |
| Developer command (`kscript db`) | Its provider may write to the command's errors, and is told so (`KSCRIPT_DEVELOPING=1`) |
| Production, CI, a program that runs | Nothing of the provider is shown, and it is not told |

Check: `cargo test --features host,debug,ide,mcp,lsp --test it provider_messages::`.

## Open

- kscript-libraries branch `feat/database-message` makes `kscript-services` write the message, only for a database on this machine. File and statement are in kscript-libraries#187.
