# Set up your editor

KScript has a language server and a VS Code extension that also works in FlowIDE. Both use the compiler's own checks, so the editor and `kscript check` agree.

## VS Code

Install the [developer profile](install.md), then run:

```sh
kscript ide install
```

Open your project folder, trust it and open a `.kscript` file. The extension finds `~/.kscript/bin/kscript`. For another location set `kscript.server.path` to an absolute path in your user settings.

Cursor, VSCodium and Windsurf take the same extension. Without a name the first editor found is used.

| You want | Run |
| --- | --- |
| Which editors are here, and which hold the extension | `kscript ide list` |
| Install it in one of them | `kscript ide install --editor cursor` |
| Install an extension file of your own, which is not checked | `kscript ide install --vsix kscript-ide.vsix` |
| Remove it | `kscript ide uninstall` |

After `kscript update`, run `kscript ide install` again. The update says so when it finds one of those editors. It starts none of them to find out.

## FlowIDE

Follow [FlowIDE desktop](install.md#flowide-desktop). Debugging from the editor applies to VS Code.

## Other editors

`kscript ide config nvim` prints the settings for Neovim and where they go. It does the same for `helix`, `sublime` and `emacs`. The Neovim settings give the server the folder with `kscript.json`, and no folder without one.

Point any other Language Server Protocol client at:

```sh
kscript lsp --env dev
```

## Common tasks

| Task | How |
| --- | --- |
| Create a project | **KScript: New Project** |
| Run the open file | **KScript: Run Script**, or Ctrl+F5 |
| Debug it | F5, see [debugging](debugging.md) |
| Debug it with files, a database or a web address | `grants` in the [launch configuration](debugging.md#debug-a-program-that-reads-files-connects-or-serves-pages) |
| Be asked again for those rights | **KScript: Forget Rights Given While Debugging** |
| Check it | **KScript: Check This File** |
| Format it | **Format Document**, see [formatting](formatting.md) |
| Run tests | The Testing view, or the link above a test |
| Generate a file | **KScript: Make** |
| Import a module | **KScript: Add Import**, or type a name and take the [suggestion](#names-from-other-files) |
| Look up a type or method | **Search Docs** |

While you type you get completion, signature help, hover, type hints, highlighting, an outline and quick fixes. Completion also works where nothing is typed yet, inside the `{ }` of a text, for the tags, attributes and style properties of an HTML block, and at the start of a query on a model. Use F12 for a definition, Shift+F12 for references and F2 to rename.

## Names from other files

Type the start of a name that the file does not have, and completion offers it with where it comes from. Taking it writes the import. An unknown name has the same as a quick fix. Completion leaves out a function whose first parameter is `self`, because it is called on a value.

**Decision (27 December).** The editor offers exported names from two places only, and writes a [listed import](language.md#imports).

| Offered | Not offered |
| --- | --- |
| Scripts of the file's project, inside the folders the editor may read, that hold declarations only | Tests, hidden folders, `target`, `node_modules`, another project inside this one, links, and anything above the granted folder |
| Libraries that `kscript.json` of the project already lists and the loader finds installed | Any other library, installed or in the catalogue |

It never adds a library, never downloads and never writes a lock. After a new library import, `kscript lock` is yours to run as before. An import the file already has of the same place takes the name in its list. Without a granted folder nothing is offered. A project's first 256 scripts, up to 4 MiB, are read, and 32 of its libraries. A script is read again only when its file or its open text changes.

## Names in migrations

Inside the quotes of a migration step, completion offers the tables and columns that the project's migrations make. `dropColumn` or `renameColumn` of a column that none of them gives the table is warned as `KS_COLUMN`. The files are only read, and the order of migrations is not considered.

## Stylesheets

A `.ks.css` or `.ks.scss` file is checked while you type: what `kscript css` would refuse is underlined as `KS_CSS`, with 0 in the place of each `{$name}`. Colours, completion and hover are the editor's own for CSS and SCSS.

## Move a type to its own file

On a `struct`, `enum` or `type` that the file does not export and that needs no other name of the file, the light bulb offers **Move Point to point.kscript**. It makes the file and imports the type back. It needs `kscript/lsp` 0.3.2 or later and an editor that can make files from an edit.

## Mistakes

The editor shows what `kscript check` lists, while you type and for every file at once.

| You see | Where |
| --- | --- |
| Every mistake of the open file | On its own line, with a quick fix where the compiler [knows the edit](formatting.md#correct-mistakes). Its code links to the [list of codes](https://kscript.orimovo.co.uk/docs/reference/errors.html), and hovering over it says why |
| The mistakes of a file it imports, also a closed one | Under that file |
| An import that leads nowhere | Once, on the import. The rest is still checked |

New files, renames, deletions and changes on disk are followed by themselves. What you typed and did not save wins over the file.

## What the editor may read

| You want | Do this |
| --- | --- |
| Check, search and rename in the whole project | Trust the window. Nothing else |
| Only one folder, for this session | **KScript: Select Project for Navigation** |
| Only open files | `"kscript.project.auto": false` in your user settings |

The server reads the folders and never writes or runs them. A project cannot give itself more: its settings, its files and its links never add a folder. Without a folder, an import of a closed file says that the file is not read, and the rest is still checked.

Other clients name up to 8 folders when they start the server.

```sh
kscript lsp --workspace ./shop --workspace ./admin --env dev
```

## Settings

| Setting | Default | Effect |
| --- | --- | --- |
| `kscript.server.path` | empty | Path to the executable |
| `kscript.project.auto` | `true` | Reads the folders of a trusted window. Only your user settings count |
| `kscript.codeLens.enabled` | `true` | Run, debug and test links above code |
| `kscript.autoCloseTags` | `true` | Closes tags inside HTML blocks |
| `kscript.blocks.dividers` | `true` | Lines between top-level blocks |

## Limits and permissions

| Limit | Detail |
| --- | --- |
| Trust | Trust only workspaces you have reviewed |
| Access | The server never runs your scripts and reads only the folders it was started with |
| Diagnostics | 50 for a file. A file with syntax mistakes shows only those |
| Open files | 64, with 1 MiB per message |
| Projects | 8 at once, each with its first 64 scripts, its tests and what they import: 512 files and 4 MiB |
| Files on disk | 1 MiB. A larger one, a link or a file outside the folders is not read |
| Rename | No project rename for fields, enum members or exported parameter labels |
| Production | Editor tools are not available with `--env prod` |

More detail is in [connect an IDE](llm.md#connect-an-ide), and in the [IDE](https://kscript.orimovo.co.uk/docs/lib/ide/) and [language server](https://kscript.orimovo.co.uk/docs/lib/lsp/) references.
