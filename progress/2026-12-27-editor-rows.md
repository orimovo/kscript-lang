# Editor rows of parity cluster K2

27 December, branch `feat/editor-rows`.

| Row | Change |
| --- | --- |
| 14-060, 12-050 | Completion where nothing is typed yet, in `{ }` of a text, for tags, attributes and style properties of an HTML block, and on the members of a loop name, a parameter without a written type and a chain. The type is the one the compiler works out for the text up to the receiver (`src/editor/members.rs`) |
| 09-117 | A verb of a model offers `.field` and `field: ` at the start of an argument and after `and`, `or` and `not` |
| 09-118 | Hover shows SQL for a declared model, with the table the compiler names |
| 14-073 | Counts above a declaration include the project's other files. One reading of each file serves all of them |
| 14-076 | `src/method_docs.tsv`: argument names, a description and a running example for every built-in method |
| 14-147 | A problem's code links to the list of codes and carries `why` and `help`; hover repeats them |
| 14-077, 15-177, 15-178, 15-179 | `kscript ide list`, `uninstall`, `install --editor` and `config`; Cursor, VSCodium and Windsurf are found; `kscript update` names the command that renews the extension |

Two changes in the compiler, both for the editor only: the type of a list of a declared type is now recorded by its name (hover showed `#0[]`), and `declared_table` gives the table of a declared model.

Run: `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- lsp completion model_ commands:: method_docs help`, and the unit tests `lsp::markup` and `update::`. `block_editor::scoped_navigation_resolves_only_eligible_exports` fails in this container, with and without the change: it needs a catalogue that the container does not have.

## Names from other files

14-061 and the import half of 14-071. The user chose to offer exports of the project's scripts and of the libraries already in `kscript.json`, never adding a library or touching a lock ([rule](../docs/editor.md#names-from-other-files)). `src/lsp/imports.rs` reads them: scripts inside the granted folder without links, libraries through the loader that checks already use. Test: `tests/lsp/protocol/editor_rows.rs::a_name_from_elsewhere_is_offered_with_its_import`. It waits for a security read.

The quick fix's title in the editor reads `Declare Import .. with ..`: kscript/lsp words every quick fix that way.

## Not done

| Row | Why |
| --- | --- |
| 14-047 | Calling a function value of the paused program needs VM work that the debugger refuses on purpose |
| 03-107 | Needs the compiler and the mask library |
| 02-110, 14-097 | Decided on 27 December: the editor uses the formatter it has for a block's language, and `kscript fmt` keeps blocks as written ([rule](../docs/formatting.md#text-blocks)). The server side is done (`holes` in `kscript/formatWithFences`); the extension is not |
| 07-079 | Needs a language for `.ks.css` in the extension before the server can help |
| 14-071 | Moving a type to its own file needs an edit that creates a file, which the protocol library cannot say |
| 14-075 | Left to a follow-up by [docs parity](../docs/docs-parity.md) |
| 14-082, 14-088, 14-148, 14-150 | Work in the extension, in kscript-libraries |

The list of codes that 14-147 links to is empty on the published site: `errorsPage` of kscript/docs gets no entries.

Unverified: the extension with these changes, the settings that `ide config` prints in the four editors, and Windows and macOS editor discovery.

The merge queue found one fault: inside a route block, completion offered to
import `group`, a method of a file already imported under an alias. A function
whose first parameter is `self` is no longer offered as a bare word. Its quick
fix stays. Checked with `tests/lsp/protocol/editor_rows.rs` and the libraries'
`tests/ide/check.py --editor` on a developer build.
