# The assistant server searches, checks and runs

`kscript mcp` has the seven tools of the old server, a resource for each docs page, HTTP on this computer, `--dir` and four protocol versions. See [the chapter](../docs/mcp.md).

| Part | Where |
| --- | --- |
| Protocol, schemas, ranking, paging | `kscript/mcp` 0.2.0 |
| Docs index, worker process, HTTP | `src/assistant.rs`, `src/assistant/` |
| `.mcp.json` | `src/agents.rs`, `src/starters.rs` |
| Cursor | `kscript/ide` 0.5.12 |

| Change | |
| --- | --- |
| A message line may have 256 KiB, it was 64 | `run_code` takes 64 KiB of code, and escaping makes it longer |
| The host needs `kscript/mcp` 0.2.0 | With an older one it stops with `KS_CATALOG`. Raise the catalogue before the next release |
| The `mcp` feature includes `docs` and `fmt` | Production builds have none of them |

Order: this branch, then the libraries, then the catalogue pin. The library tests of kscript-libraries need this compiler.

Checks: `cargo test --test it mcp agents:: profiles::`, `kscript test libraries/kscript-mcp` and `tests/ide/check.py` in kscript-libraries. Not tried: Cursor itself.
