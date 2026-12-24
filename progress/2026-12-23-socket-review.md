# Socket review fixes

Three Low findings of the security review, each reproduced by a test that failed first.

| Finding | Fix |
| --- | --- |
| `maxMessage` under 115 left no room for a full control frame | Read room is at least 125 + 16 |
| Queued messages ran after an app `close`, `closeAll` or replace | Dropped, and the queued counts with them. A peer's close still delivers them |
| A closing socket that read slowly had no end | Dropped 30 s after closing began |

- Docs: repeated headers in `docs/security.md`, and STEP10-1 closed in the scratch pad.
- Check: `cargo test --lib -- sockets::tests::closing`.
- Executed on macOS only.
