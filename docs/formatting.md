# Format and lint your code

`kscript fmt` puts your files in the standard KScript style. `kscript check` lists every mistake. The developer command also warns about naming and deprecated calls.

## Format your files

```sh
kscript fmt                       # the whole project
kscript fmt main.kscript src      # these files and folders
kscript fmt --stdout main.kscript # print one file, change nothing
```

A file is only written when its text changes, in one step and with its permissions kept. A file with a syntax mistake is named and left as it is, and the others are still formatted.

In VS Code use **Format Document**, or **Format Project** for the whole workspace. Review and save the changes.

## Check formatting in CI

```sh
kscript fmt --check
```

```text
src/price.kscript
src/tax.kscript
2 of 41 files are not formatted. Run kscript fmt.
```

| Exit code | Meaning |
| --- | --- |
| 0 | Every file is tidy, or was made tidy |
| 1 | `--check` found an untidy file |
| 2 | The words of the command are wrong, or the one file it names cannot be read |
| 3 | A file could not be read, formatted or written |

With `--json` the result holds `checked` and a list: `changed`, or `unformatted` with `--check`. With `--stdout` it is `formatted`.

## Which files it takes

`kscript fmt` formats the files of every project below the folder you name. It never touches a library that you installed.

| `kscript.json` says | Then `kscript fmt` |
| --- | --- |
| `"acme/pricing": {"path": "libs/pricing"}` | Formats it. The folder is yours |
| `"kscript/csv": {"path": "libraries/kscript-csv", "pin": {...}}` | Leaves it alone. `kscript lib add` installed it, and the pin holds every byte |

| Taken | Left alone |
| --- | --- |
| Without a path, the project of the nearest `kscript.json` above you | Links, and what they lead to. One that you name is refused |
| Every `.kscript` file in a folder, also in a project inside it | Folders that start with a dot, `target` and `node_modules` |
| A `.kscript` file you name | Installed libraries. One that you name is refused, and `--stdout` still prints its files |

A `kscript.json` that cannot be read stops the command (`KS_MANIFEST`), because it says which libraries are installed.

A walk stops at 10,000 files, at 4,096 names in one folder and at 64 folders deep. A file that changes while it is formatted is left alone and reported. `kscript fmt` works in dev, local and CI, and refuses only `--env prod`.

## What the formatter does

| Changes | Keeps |
| --- | --- |
| Indents with four spaces and fixes spacing | Comments |
| Puts each statement on its own line and drops `;` | Literals as you wrote them |
| Rewrites `&&`, `\|\|` and `!` to `and`, `or`, `not` | Indentation inside view markup |
| Uses `\n` line endings, or `\r\n` when the whole file does | Line breaks inside brackets, before `->` and around operators |
| Keeps one blank line where you had several | The line break at the end of the file |
| Drops blank lines at the start and the end of a file and of a `{ }` block | One blank line between any two things |

It never adds a blank line. `=>` and the `{` of a body stay on the line they belong to. It does not load imports, and files over 4 MiB are refused (`KS_LIMIT`).

## Long lines

A line of more than 100 characters is broken at its `->` chain, inside its longest pair of brackets (one item to a line), or before `and`, `or`, `+` and `??`. A long `//` or `///` comment on a line of its own goes on in a comment below. Text, a comment behind code, and a comment that looks aligned by hand or holds an example are left as they are, so a line can stay long. No break changes what the program means.

## Leave part of a file alone

```kscript
// kscript-fmt: off
let grid = [1,0,0,
            0,1,0,
            0,0,1]
// kscript-fmt: on
```

Without `on`, the rest of the file is left alone.

## Settings of a project

```json
{"schemaVersion": 1, "fmt": {"indent": 2, "width": 80, "lineEndings": "lf", "exclude": ["generated", "old/table.kscript"]}}
```

| Setting | Takes | Default |
| --- | --- | --- |
| `indent` | 1 to 8 spaces | 4 |
| `width` | 0 to 1000 characters. 0 wraps nothing | 100 |
| `lineEndings` | `lf` or `crlf` | What each file has |
| `exclude` | Files and folders below `kscript.json` | None |

The nearest `kscript.json` above a file decides, for the command and for the editor. `--stdout` also prints an excluded file. Changing `fmt` does not change the lock.

## Text blocks

`kscript fmt` keeps the text of a ```` ``` ```` block as it is written.

**Decision (27 December).** In an editor, a block is formatted by the formatter that the editor already has for the block's language, such as SQL, JSON, CSS or HTML. KScript ships none. Without one, the block stays as typed.

| Rule | Behaviour |
| --- | --- |
| What KScript or a library fills in, such as `{id}`, `{$brand}`, the slots of an HTML block, and `?`, `:name` or `$1` in SQL | Has to come out unchanged, in the same order. Otherwise the block stays as typed |
| Who tells the editor | `kscript/formatWithFences` gives each block's language, place and these pieces (`holes`). `kscript/holes` gives those of the formatter's new text, and the two lists must match |
| A block with more than 1,024 such pieces | Is not given to the editor, so it stays as typed |
| The extension | Does this from kscript-ide 0.5.18 |

## Find mistakes

```sh
kscript check main.kscript
```

```text
lib/tax.kscript:1:34  KS_CALL  Unknown function rond
main.kscript:3:18     KS_TYPE  Value does not satisfy the declared type
main.kscript:7:6      KS_NAME  Unknown name totl. Did you mean total?
3 mistakes in 2 files
```

Every command that compiles shows this list: `check`, `run`, `serve`, `build` and `test`. The editor shows the same one.

To check every script, also one that nothing imports, name a folder or several files. `--fix` and `--warnings-as-errors` work the same way.

```sh
kscript check .
```

It leaves out hidden folders, `target`, `node_modules` and folders with a `kscript.json` of their own. `kscript check` with no name still checks the main program.

| Rule | Example |
| --- | --- |
| What follows from a mistake is not listed | After `let total = totl`, `echo total + 1` is silent |
| A name with a written type keeps it | After `let price: int = "a"`, `price` is an `int` |
| A lock to review comes first and in full, and hides nothing | `kscript run main.kscript --locked` without a lock lists the mistakes too |
| A file with syntax mistakes lists those first, and no others | Correct them to see the rest |
| At most 50 for a file and 200 for a run | The last line counts the rest. With thousands of mistakes the search stops early, and there are more than it says |

The small production command shows the same list as the developer command.

With `--json` the list is `diagnostics`. Its first entry is the mistake that stopped the compiler, and `more` counts what was cut.

## Correct mistakes

```sh
kscript check main.kscript --fix
```

```text
Fixed  main.kscript:3:14  toUpperCase -> upper
Fixed  main.kscript:4:12  ->size() -> .length
main.kscript:7:6  KS_NAME  Unknown name totl. Did you mean total?
1 mistake in 1 file
```

It writes what is certain, checks again, and lists what is left. The exit code is 0 when nothing is.

| Written by `--fix` | Only suggested |
| --- | --- |
| Another word for the same thing: `len(x)`, `->size()`, `->toUpperCase()`, `->str()` | A name that looks alike: `totl` for `total`, `->tirm()` for `->trim()` |
| Brackets after a property: `user.tags->length()` | A method that works differently: `->sort()` for `->sortBy(..)`, or takes other arguments: `->strip("/")` |
| `int[]`, which is `list<int>` | The arms that a `match` leaves out, and anything with a comment inside its brackets |
| `html.page(..)` where the import `web` offers `html`, as `web.html.page(..)` | The replacement of a deprecated function that does more than pass its parameters on to the new one |

| It changes | It never changes |
| --- | --- |
| Files of the project of the program, also in a folder that `kscript.json` names with `path` | An installed library, a link (one that you name is refused), a dot folder, `target`, `node_modules`, and files outside the project |

With `--json`, a mistake with a known correction has `edits` and `certain`, with or without `--fix`. Offsets are bytes of the file. `fixed` lists what `--fix` wrote.

```json
{"code":"KS_METHOD","start":64,"end":75,"edits":[{"start":64,"end":75,"text":"upper"}],"certain":true}
```

`--fix` needs the developer command. The editor offers every edit as a quick fix.

## Lint

There is no separate lint command: `kscript check` of the developer command warns too. The production command lists mistakes, and two warnings about what a request does: `KS_SKIPPED` and `KS_BUILT_IN_NAME`. Errors fail the command. Warnings do not: they appear in `diagnostics` and the exit code is 0. The editor shows the same ones and fades unused code.

| Warning | Meaning |
| --- | --- |
| `KS_UNUSED` | An import, a binding, a function that is not exported, or a parameter of one, that nothing reads |
| `KS_DEAD_CODE` | A line after one that always returns, throws, breaks or continues |
| `KS_DROPPED` | A comparison whose answer nothing uses |
| `KS_NOT_CALLED` | A function printed where a call was meant |
| `KS_PLAIN_BRACES` | A name of the file in braces in text with single quotes, which prints the braces |
| `KS_COMMENT_DIVIDE` | `let h = minutes // 60`: `//` starts a comment, so nothing is divided |
| `KS_ELSE_RETURN` | An `else` after branches that all leave. Only in the `strict` standard |
| `KS_UNCAUGHT` | A script calls a function that throws, of this file or an imported one, with no `catch` around the call. It names the errors that can come out, up to 20. Only in the `strict` standard |
| `KS_BAD_BLOCK` | A line of a library's block that the library's [line rules](blocks.md#rules-for-the-lines-of-a-block) call a mistake, or lines of two kinds in one block |
| `KS_BAD_CSV` | A ` ```csv ` block with a quote that has no partner, a quote inside a field that does not start with one, text after a closing quote, or a control character. Rows of different lengths are not checked, as the reader can be told to take them |
| `KS_BAD_JSON` | A ` ```json ` block that is not JSON. An error when the fence line [names a type](language.md#a-block-read-as-a-type) |
| `KS_BAD_YAML` | A ` ```yaml ` block that indents an entry with a tab, opens a bracket that is never closed, has a second `: ` in plain text or repeats a key of one map. Nothing else of YAML is checked, and a block with quotes or block text is mostly left alone |
| `KS_BANNED` | An import or a function that `check.ban` of `kscript.json` names. See [bans](#bans-of-your-own) |
| `KS_TYPE_LOST` | A method of a [`type` block](native-types.md#methods-of-a-type) called on a value whose type is not known, such as an item of an untyped list. Give the value its type |
| `KS_KEPT_OLD` | `let top = stack->pop()` where the answer holds the changed stack and nothing reads it |
| `KS_MINUS` | A minus written into a number that `->` or `**` follows, as in `-5->abs()` or `-2 ** 2`. Write `(-5)->abs()` or `-(5->abs())` |
| `KS_KEY` | `m.nme` where `m` is a `let` that holds a map written in the program with no such key |
| `KS_MASK` | A drawing of `kscript/mask` is empty, or a rule names a symbol it does not have |
| `KS_NAMING` | A name breaks the convention (some type names are errors) |
| `KS_CATCH` | A lowercase `catch` word that looks like an error name |
| `KS_CATCH_UNKNOWN` | A `catch` of an error name that no file declares, throws or writes as a text |
| `KS_RETURN` | A `fn` block that can end without a value, given to `map`, a sort key and the like on a value of no known type. On a known list or text it is an error |
| `KS_RETURN_TYPE` | A result type that a returned fence does not need, or that changes what it means |
| `KS_DEPRECATED` | You call something marked `@deprecated` |
| `KS_DOC` | A doc comment names a parameter with `@param` that the function does not have |
| `KS_THROWS` | A function throws a type its `@throws` does not list |
| `KS_ERROR_NAME` | A `catch` or `throw` name that looks like a misspelling of another |
| `KS_SKIPPED` | A field of an exposed model that is never sent |
| `KS_ALLOW` | A comment that allows a warning that is not there |

`KS_EXPERIMENTAL` is reported the same way, as information.

A name that starts with `_` can stay unused. An import of a file that declares a block, such as a job, a queue or a model, is used, also when the block is further down its imports: the block is found without its name. An unused function is reported once, without its parameters. A function that is passed as a value keeps its parameters. `kscript check FILE --fix` removes unused imports and leaves other unused code alone.

This program checks, with a warning on `My_total`.

```kscript error
let My_total = 1
echo My_total
```

The naming rules are under [naming and bindings](language.md#naming-and-bindings): lower camelCase for values and functions, PascalCase for types. Only the file you name gets warnings, not its imports.

## Allow one line

A comment above a line allows the warnings it names there. Write why after the codes.

```kscript
// kscript: allow KS_NAMING the service spells it this way
let Total = 1
echo Total
```

## Levels for a project

`check` in `kscript.json` sets the level of each warning: `off`, `warning` or `error`. An `error` makes `kscript check` exit with code 1.

`kscript check` exits 0 when it finds nothing to stop for, 1 when it finds mistakes, 2 for a command written wrong or a file it cannot read, and 3 when it could not finish, such as for a limit. A lock that is stale under `--locked` is a mistake it found, so it exits 1.

```json
{"schemaVersion": 1, "check": {"standard": "strict", "KS_UNUSED": "error"}}
```

| Standard | What it warns about |
| --- | --- |
| `recommended` | Everything above except `KS_ELSE_RETURN` and `KS_UNCAUGHT`. The default |
| `strict` | Everything |
| `owner/name` | The `check` of a dependency's `kscript.json`. It is data: nothing of the package runs |

A compile error cannot be lowered. `KS_SKIPPED` guards what a response sends, so only a line can allow it, not `kscript.json`. `kscript check FILE --print-config` shows each level and where it comes from. Changing `check` does not change the lock.

## Bans of your own

`check.ban` names what not to use, each with why, in a project or in a package that offers a standard:

```json
{"schemaVersion": 1, "check": {"ban": {"kscript/process.run": "Use the job queue"}}}
```

A key is an import as it is written (`owner/name`), or one function of it (`owner/name.function`). `kscript check` then reports `KS_BANNED` in the file it checks and in the other files of your application that it loads, not in packages. The same function that arrives through another library's bundle is under that library's name.

A project adds to the list of its standard and cannot take a name from it. `KS_BANNED` itself has a level like every warning, and a line can allow it. It is a warning for people, not a permission: [grants](security.md) decide what a program can reach. The list holds at most 64 names, and each reason at most 200 bytes.

## Fail CI on warnings

```sh
kscript check main.kscript --warnings-as-errors
```

The report is the same, with each warning in it. The exit code is 1 when there is one. `KS_EXPERIMENTAL` is information and does not count.

Run this with the developer command. The production command looks for no warnings but `KS_SKIPPED` and `KS_BUILT_IN_NAME`, so it refuses `--warnings-as-errors`, a rule that `kscript.json` sets to `error` and a standard of a package, each with `KS_LINT_UNAVAILABLE`. It never passes where a warning was to fail.

See the [formatter reference](https://kscript.orimovo.co.uk/docs/lib/fmt/).
