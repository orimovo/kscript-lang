# Editor and check rows of group N5 (first half)

| Row | Change |
| --- | --- |
| 14-146 | Words from other languages say the KScript way, with an edit (`src/syntax.rs`, `src/compiler/suggest.rs`) |
| 14-064 | Parameter help for `alias.name(` and a listed import |
| 14-062 | Completion inside an import path. Names only, inside the folder the editor was given, no links followed. Only package names are offered from `kscript.json` (review: another key could write code on accept, a linked folder let the manifest be read from outside; both in `lsp::an_import_path_completes`) |
| 14-068 | A move to another folder updates imports both ways, only in a selected workspace |
| 14-102 | `check --warnings-as-errors` |
| 14-149 | Completion of attributes and documented parameters |
| 14-072, 14-151 | Already on main, ticked |

Check: `cargo nextest run --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -E 'test(/^(lsp|mistakes)::/)'`.

Not done: run on Windows and Linux (left to Branch tests), and a try in VS Code (the server is tested over its protocol).
