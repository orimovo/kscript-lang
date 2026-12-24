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
| Chrome 0.1.0 when the catalogue has no entry, older command names, versions 0.1.0 to 0.3.1 of `kscript/lsp`, a `version` for `kscript/ide` and `kscript/test` | The catalogue has 0.1.1 and 0.3.2. The other two are packages with files |
| `KS_LOCK_STRAY` and the hint for `app { }` | They were for projects from before one lock and before `bootstrap` |
| Steps and tests that passed over an older catalogue | The pinned one has `kscript/docs` and the issue tracker |

| ⚠️ What a person sees | Before | Now |
| --- | --- | --- |
| `kscript migrate FILE --dry-run` | A list of edits | `KS_USAGE` |
| A component with markup and no view library | `KS_CALL`: missing block export `view` | `KS_VIEW`: import a view library |
| `"kscript/lsp": {"version": "0.3.1"}`, `"kscript/ide": {"version": …}` or `"kscript/test": {"version": …}` in `kscript.json` | Accepted | `KS_MANIFEST` |
| A project with an earlier adapter, such as `kscript/http` 0.3.0-rc.3. ⚠️ `make app` of version 0.16.0 writes that one | Runs | `KS_CALL` with the name of the package: replace its folder, then `kscript lock` |
| `app { … }` in an entry | `KS_RENAMED` | `KS_IMPORT` |
| A global tool file with the bare command as its name | Used | `KS_LOCK_DRIFT`: delete it |

| Kept, because a library on main still needs it |
| --- |
| `interface` for a record with fields, `_` in a `match`, and plain `//` lines as a description |
| Locks with schema version 1, and digests of the app's own files in one |
| A project command with a `selector` (`kscript/release`), a `field` hook with `typeName`, and `declare` with `render` called by hand |
| Both `kscript/io` adapters. The native orimovo.co.uk (`orimovo/orimovo`, `native/`) locks 0.1.1. That row can go once the site has 0.2.0 |

Left for later: the `context` hook of a block library has no user, but `feat/typed-forms` rewrites the same lines.

| Checks | Result |
| --- | --- |
| Each starter (`app`, `--api`, `--fullstack`, `--web`) made with catalogue 476.1, and again with 542.1 | Passes its own tests. The three web ones start and answer |
| A component of the real `kscript/component` with and without `kscript/view` | Compiles, and is refused at the markup |

The kill test of the libraries (`tests/queue_insight.py`) once left a job in `ks-lane-imports`, and passed when repeated with the same two commits. A compiler without this change (`c174bb95`) failed the same way.

## Independent review

| Found | Now |
| --- | --- |
| An adapter of another release was refused as "Unknown function hostReceive", inside a library file | The refusal names the package and says what to do |
| No test failed when the other files of an adapter were not compared, or its name was not | `an_adapter_passes_only_with_exactly_the_files_of_its_row` |
| No test for markup with another library as `view`, or under a lower-case name, for a renamed tool file, or for a tool in a library's manifest | One case for each |
| [install.md](../docs/install.md) still described the pin of Chrome 0.1.0 | Removed |

| Checked by the reviewer, with catalogues 476.1, 542.1 and 556.1 | Result |
| --- | --- |
| 0.16.0 and this compiler make the four starters | The same files, apart from the libraries of each catalogue |
| Every library added, locked, checked and run from a program that imports it | All, apart from the five tools that no program imports |
| orimovo.co.uk built with `--locked` by 0.16.0 and by this compiler | The same 288 pages, byte for byte |
| 43 small programs with markup, blocks and old spellings, on 0.16.0 and here | They differ only where the table above says so |
