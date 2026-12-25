# Scripts joined with the third train

Main `bb9d4dcc` merged into `feat/scripts`. Both branches had built a log of failed requests.

| Kept | From |
| --- | --- |
| `log::request`, `Program.places` as the only table of lines, `--no-places` | Scripts |
| The route, the line of a request that works, the developer's error page | HTTP |

| Changed behaviour | Where |
| --- | --- |
| A failed request is one logger line: text at a terminal, else JSON. No `Request failed key=value` text | `src/failures.rs`, `src/log.rs` |
| An answered request is `request answered` at level `info`, so `--log-level warn` hides it | `src/log.rs` |
| `method` is left out for a word that HTTP does not name | `src/failures.rs` |
| The developer's own request logs the message as `message_` | `src/log.rs` |

Checks: `tests/request_log.rs`, `tests/logging.rs`. Narrow tests with `--features host,mcp,fmt,lsp,debug,ide,fast-build` on macOS. The full run is on GitHub.

`--steps N` alone is allowed, as Scripts has it: main refused it without `--deadline`.

Open: SCRIPTS-JOIN-2 in the [scratch pad](../SCRATCHPAD.md). Later repairs: [the next note](2026-12-25-scripts-repairs.md).
