# Format and lint your code

`kscript fmt` prints a file in the standard KScript style. `kscript check` reports errors and also warns about naming and deprecated calls.

## Format a file

```sh
kscript fmt main.kscript --env dev
```

The command prints the result and leaves your file alone. It needs `--env dev`, `local` or `ci`, because the default is production.

In VS Code use **Format Document**, or **Format Project** for the whole workspace. Review and save the changes.

## Write the result back

Piped output is JSON, so take the text out with `jq`. The file is only replaced if formatting works.

```sh
kscript fmt main.kscript --env dev --json | jq -ej .result.formatted > main.tmp && mv main.tmp main.kscript
```

## Check formatting in CI

```sh
kscript fmt main.kscript --env ci --json | jq -ej .result.formatted | diff - main.kscript
```

`diff` fails when the file is not formatted.

## What the formatter does

| Changes | Keeps |
| --- | --- |
| Indents with four spaces and fixes spacing | Comments |
| Puts each statement on its own line and drops `;` | Literals as you wrote them |
| Rewrites `&&`, `\|\|` and `!` to `and`, `or`, `not` | Indentation inside view markup |
| Uses `\n` line endings | Line breaks inside brackets, before `->` and around operators |
| Keeps one blank line where you had several | The line break at the end of the file |

It never adds a line break to a long line. `=>` and the `{` of a body stay on the line they belong to.

There are no style options. It formats one file at a time and does not load imports. A syntax error stops it, and files over 4 MiB are refused (`KS_LIMIT`).

## Lint

There is no separate lint command. Run:

```sh
kscript check main.kscript
```

Errors fail the command. Warnings do not: they appear in `diagnostics` and the exit code is 0.

| Warning | Meaning |
| --- | --- |
| `KS_NAMING` | A name breaks the convention (some type names are errors) |
| `KS_RETURN_TYPE` | A result type that a returned fence does not need, or that changes what it means |
| `KS_DEPRECATED` | You call something marked `@deprecated` |
| `KS_THROWS` | A function throws a type its `@throws` does not list |

`KS_EXPERIMENTAL` is reported the same way, as information.

This program checks, with a warning on `My_total`.

```kscript error
let My_total = 1
echo My_total
```

The naming rules are under [naming and bindings](language.md#naming-and-bindings): lower camelCase for values and functions, PascalCase for types.

Only the file you name is linted, not its imports. Rules cannot be configured or silenced.

## Fail CI on warnings

```sh
kscript check main.kscript --json | jq -e '.result.diagnostics == []'
```

See the [formatter reference](https://kscript.orimovo.co.uk/docs/lib/fmt/).
