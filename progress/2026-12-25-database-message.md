# The database's own message, while developing

Parity row 14-127: a failed migration step said only its code.

| Done | |
| --- | --- |
| Developer command that a person watches | A provider is told so (`KSCRIPT_DEVELOPING=1`) and can put a note beside a reply. The host prints it as one clean line, at most 500 characters |
| Pipe, log, CI, production, a launch setup that extends them | Nothing is shown and the provider is not told |
| What a provider prints | Discarded, as before |
| `terminal::clean` | Also replaces U+2028 and U+2029 |

A note is a reply field with bit 30 in its size. It is no value of the reply.

Check: `cargo test --features host,debug,ide,mcp,lsp --test it provider_messages::`. The launch setup case needs the released catalogue.

Not checked: Windows (no terminal test there), Linux locally.

## Open

- kscript-libraries branch `feat/database-message` makes `kscript-services` send the note, only for a database on this machine. File and statement are in kscript-libraries#187.
