# Code for earlier native versions is gone

Unreleased. Native KScript has no users outside this organisation, so nothing keeps an earlier native version working. The move from C# KScript, every check and going back to an earlier installed version are unchanged.

| Production CLI, measured by CI | `0ebb4e21` | `f698b4f1` | Change |
| --- | ---: | ---: | ---: |
| Linux x86-64 glibc | 2,521,368 | 2,503,968 | −17,400 |
| Linux x86-64 musl | 2,565,488 | 2,548,144 | −17,344 |

| Removed | Why nothing needs it |
| --- | --- |
| The second set of `make app --api` and `--fullstack` templates, and the checks that chose it | Every library it was for is in catalogues 476.1 and 542.1 |
| `kscript migrate` | It listed `interface` records of native programs. C# KScript has none |
| 16 digests of earlier `kscript/http`, `service`, `redis` and `process` adapters | Catalogues 476.1 and 542.1 and the libraries on main do not have them. The refusals stay |
| Views as data: `declare(source, refs, values)` and the `view` hook of a component library | `kscript/view` has a sealed `Html` since 18 December, and no published component library has the hook |
| Chrome 0.1.0 when the catalogue has no entry, older command names, versions 0.1.0 to 0.3.1 of `kscript/lsp` | The catalogue has 0.1.1 and 0.3.2 |
| `KS_LOCK_STRAY` and the hint for `app { }` | They were for projects from before one lock and before `bootstrap` |
| Steps and tests that passed over an older catalogue | The pinned one has `kscript/docs` and the issue tracker |

| ⚠️ What a person sees | Before | Now |
| --- | --- | --- |
| `kscript migrate FILE --dry-run` | A list of edits | `KS_USAGE` |
| A component with markup and no view library | `KS_CALL`: missing block export `view` | `KS_VIEW`: import a view library |
| `"kscript/lsp": {"version": "0.3.1"}` in `kscript.json` | Accepted | `KS_MANIFEST` |

| Kept, because a library on main still needs it |
| --- |
| `interface` for a record with fields, `_` in a `match`, and plain `//` lines as a description |
| Locks with schema version 1, and digests of the app's own files in one |
| A project command with a `selector` (`kscript/release`), a `field` hook with `typeName`, and `declare` with `render` called by hand |
| Both `kscript/io` adapters: 476.1 has 0.1.1, and 542.1 has 0.2.0. The first can go once no project of ours uses 476.1 |

Left for later: the `context` hook of a block library has no user, but `feat/typed-forms` rewrites the same lines.

| Checks | Result |
| --- | --- |
| Each starter (`app`, `--api`, `--fullstack`, `--web`) made with catalogue 476.1, and again with 542.1 | Passes its own tests. The three web ones start and answer |
| A component of the real `kscript/component` with and without `kscript/view` | Compiles, and is refused at the markup |

The kill test of the libraries (`tests/queue_insight.py`) once left a job in `ks-lane-imports`, and passed when repeated with the same two commits. A compiler without this change (`c174bb95`) failed the same way.

Not done: an independent security review. [OLD-1](../SCRATCHPAD.md) says what to look at.
