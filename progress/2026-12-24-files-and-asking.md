# Changing files and asking a person

Unreleased, `host` builds. Decided by the user on 24 December. Security-relevant: new host operations, a new flag and a new right for packages.

| What | Where |
| --- | --- |
| `--edit DIR` replaces, extends, moves and deletes. `--write DIR` still only creates | [rules](../docs/security.md#changing-files) |
| `terminal.ask`, passwords, menus. No flag for your own script, `"host": ["ask"]` for a package | [rules](../docs/security.md#asking-a-person) |
| Listing, size, changed time and `readTextOrNull` under `--read` | [guide](../docs/storage.md#change-files) |
| Colours leave a pipe alone, standard error, width of the terminal | `kscript/terminal` |

| New operation | Right |
| --- | --- |
| `hostStat`, `hostList` | `read` |
| `hostCreateFolder` | `write` |
| `hostCopy` | `read` and `write` |
| `hostReplace`, `hostAppend`, `hostMove`, `hostDelete` | `edit` |
| `hostAsk`, `hostAskHidden` | `ask` |
| `hostTerminal`, `hostPrintError` | none |

⚠️ Changed for existing programs:

| Before | Now |
| --- | --- |
| A missing file inside a granted folder is `KS_GRANT` | `KS_FILE_MISSING` |
| `--exec` or `--service` with any other grant | Refused when the program is inside the `--edit` folder |
| A `--service` program sees no mark | It has `KSCRIPT_STDIN=frames` in its environment |

**Order.** This change first. Then `feat/io-files-and-ask` in kscript-libraries (`kscript/io` 0.2.0, `kscript/terminal` 0.1.0-rc.2), whose checks build this one. Then the catalogue raise and a release with both. After the raise, take `fragment` off the new examples in [quickstart](../docs/quickstart.md#ask-and-answer) and [storage](../docs/storage.md#change-files): they need the new packages to be checked.

Checks: `cargo test --features host,lsp,fast-build --test it -- edit_files:: asking::`, `cargo test --features host,lsp,fast-build --bin kscript -- disk::`, and `python3 -B tests/io_files.py KSCRIPT` and `python3 -B tests/terminal.py KSCRIPT` in kscript-libraries.

Size of the minimal CLI (`x86_64-unknown-linux-musl`, each from a clean build): 2,986,200 bytes, 1,280 more than its base at 2,984,920. That is the text of four codes and one line of help.

An independent review found two faults, both fixed: a read that followed a link put there after its check, and Ctrl-C at a question in a named environment. [What it ran and what it read](../SCRATCHPAD.md).

Not run: Windows, Linux beyond a build.
