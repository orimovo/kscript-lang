# Set up your editor

KScript has a language server and a VS Code extension that also works in FlowIDE. Both use the compiler's own checks, so the editor and `kscript check` agree.

## VS Code

Install the [developer profile](install.md), then run:

```sh
kscript ide install
```

Open your project folder, trust it and open a `.kscript` file. The extension finds `~/.kscript/bin/kscript`. For another location set `kscript.server.path` to an absolute path in your user settings.

## FlowIDE

Follow [FlowIDE desktop](install.md#flowide-desktop). Debugging from the editor applies to VS Code.

## Other editors

Point any Language Server Protocol client at:

```sh
kscript lsp --env dev
```

## Common tasks

| Task | How |
| --- | --- |
| Create a project | **KScript: New Project** |
| Run the open file | **KScript: Run Script**, or Ctrl+F5 |
| Debug it | F5, see [debugging](debugging.md) |
| Check it | **KScript: Check This File** |
| Format it | **Format Document**, see [formatting](formatting.md) |
| Run tests | The Testing view, or the link above a test |
| Generate a file | **KScript: Make** |
| Import a module | **KScript: Add Import** |
| Look up a type or method | **Search Docs** |

While you type you get completion, signature help, hover, type hints, highlighting, an outline and quick fixes. Use F12 for a definition, Shift+F12 for references and F2 to rename.

## Search and rename across files

By default the server only reads open files. Run **KScript: Select Project for Navigation** and choose your project folder. Definitions, references and renames then include closed files. Other clients start the server like this.

```sh
kscript lsp --workspace ./shop --env dev
```

The index is a snapshot. Restart the server (**KScript: Restart Language Server**) after you change dependencies or edit files outside the editor.

## Settings

| Setting | Default | Effect |
| --- | --- | --- |
| `kscript.server.path` | empty | Path to the executable |
| `kscript.codeLens.enabled` | `true` | Run, debug and test links above code |
| `kscript.autoCloseTags` | `true` | Closes tags inside HTML blocks |
| `kscript.blocks.dividers` | `true` | Lines between top-level blocks |

## Limits and permissions

| Limit | Detail |
| --- | --- |
| Trust | Trust only workspaces you have reviewed |
| Access | The server never runs your scripts. Choosing a navigation folder grants read access for that session |
| Diagnostics | Errors are reported one at a time |
| Open files | 64, with 1 MiB per message |
| Navigation index | The first 64 top-level scripts and their imports |
| Rename | No project rename for fields, enum members or exported parameter labels |
| Production | Editor tools are not available with `--env prod` |

More detail is in [connect an IDE](llm.md#connect-an-ide), and in the [IDE](https://kscript.orimovo.co.uk/docs/lib/ide/) and [language server](https://kscript.orimovo.co.uk/docs/lib/lsp/) references.
