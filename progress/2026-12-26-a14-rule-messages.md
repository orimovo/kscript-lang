# A message of its own for a rule

Parity rows 02-088 and 01-058, the message half. A failed rule now says which one it was.

| Done | |
| --- | --- |
| Syntax | `else "..."` after `min`, `max`, `oneOf`, `not`, `pattern` and a `rule` line |
| `errors` | ⚠️ New keys: `rule` for a broken rule of a type or field, `message` when written |
| Elsewhere | A literal that breaks the rule fails `check` with the message; `describe` lists messages |
| Storage | Kept in `Rule::checks` with a `$` term, so the image and native formats hold them already |

Check: `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it rule_messages::`.

## Open

- `check:`, a type's own pure function, is approved and not built.
- A library that changes some columns of a stored record is not given the message of a `rule` line (`kscript/orm`).
- `terminal.ask` shows its own text for a `Type` failure, not the rule's message.
- `rule match` lines take no message.
