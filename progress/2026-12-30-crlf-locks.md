# A lock reads CRLF as LF

Git for Windows checks text out with CRLF line ends (`core.autocrlf=true`). Every lock hashed the bytes, so a fresh clone reported `KS_LOCK_DRIFT` for each command. A lock now reads CRLF as LF, and nothing else as anything else. An LF project has the hashes it had, so its locks stay valid. A lock that was made from CRLF files differs once and is written again.

| What holds project text | Now |
| --- | --- |
| Application manifest, in `kscript.lock`, `kscript.dev.lock` and `kscript.libs.lock` | CRLF as LF |
| Manifest, source and contract files of each package in the locks | CRLF as LF |
| The lock file itself, which must be in the form this tool writes | CRLF as LF |
| Sources in a command lock | CRLF as LF |
| Custom error page | Already left CR out |
| Pins of an installed or published library, the library store, signed lists, rights by digest | Exact: they name the bytes that a publisher released or signed |
| Records of installed commands and downloaded programs | Exact: they hold released bytes, and embedded source keeps its own line ends |
| Test history, editor and reload change detection | Exact: they only notice a change and are never committed |
| `.env` and `.env.example` | Not pinned by any lock |
| What `kscript make` would write, compared with the file | Exact: it shows what would change |

Each CRLF counts as LF, so a file with mixed line ends matches when nothing else differs. A CR alone never counts as a line end.

A library copy in the project that is signed, or a reviewed adapter, stays exact: CRLF bytes are not the signed bytes. So new projects get `.gitattributes` with `* text=auto eol=lf`, and a copy that differs only in its line ends now says so, with the line to add and the git commands to get the files back, in place of a bare `KS_CALL`. Nothing is granted.

Follow-up: `lib add` and `lib update` should write `libraries/** -text` as `lib vendor` of PR 904 does, once that is in.

```sh
cargo test --locked --features host,ide,fast-build --test it -- project_locks:: cli::a_web_project
```

Run on Linux: the command, and a clone with `core.autocrlf=true` of a project with path libraries, before and after. The CRLF case fails without the change. The test clones a new and an old web project with `core.autocrlf=true` and follows the message. Not run: Windows outside CI. No test makes a command lock from CRLF files. `kscript fmt --check` on CRLF files was not tried.
