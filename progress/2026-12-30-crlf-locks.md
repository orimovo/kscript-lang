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

⚠️ Not solved: a library copied into the project that takes its rights from the signed list, such as `kscript/io` of `kscript make app --web`, gets none from CRLF bytes and the program fails with `KS_CALL`. A `.gitattributes` with `* text=auto eol=lf` avoids it.

```sh
cargo test --locked --features host,ide,fast-build --test it -- project_locks::
```

Run on Linux: the command, and a clone with `core.autocrlf=true` of a project with path libraries, before and after. The CRLF case fails without the change. Not run: Windows outside CI. No test makes a command lock from CRLF files. `kscript fmt --check` on CRLF files was not tried.
