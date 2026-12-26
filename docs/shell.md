# Try lines in the shell

`kscript shell` runs each line as you type it and shows its value. The next line sees everything from the lines before it.

```text
$ kscript shell --read .
ks> let price = 7.75
ks> price * 2
15.5  float
ks> fn twice(n: int): int {
...     return n * 2
... }
ks> twice(4)
8  int
ks> twice("x")
error[KS_TYPE]: Value has the wrong type
ks> price
7.75  float
ks> import "kscript/io" as io
ks> io.readText("a.txt")
"hi"  string
ks> struct User { name: string, password: hidden string }
ks> User(name: "Ada", password: "x")
{name: "Ada", password: <hidden>}  User
ks> exit
```

An error also shows the place and a fix, as `kscript run` does. The example shortens that.

| You type | What happens |
| --- | --- |
| A value, such as `price * 2` | Shows the value and its type. `null` shows nothing |
| `let`, `var`, `fn`, `struct`, `import` and any other statement | Runs or declares it, and shows nothing |
| `list->push(4)` for a `var` | Changes the variable, as in a file |
| An open bracket, comment or text block, or an operator at the end | `...` asks for the rest. Two empty lines give up |
| `} else {` | Keep it on one line. After a `}` alone the block is complete |
| `exit` or Ctrl-D | Ends the shell. Ctrl-C does too, also in the middle of a line that runs |

## Give it rights

The shell may do nothing outside itself until you start it with a right. The flags are those of [`kscript run`](security.md): `--read DIR`, `--write DIR`, `--edit DIR`, `--read-env NAME`, `--connect IP:PORT`, `--service FILE` and `--exec FILE`.

No line can add a right. Without one the error names the flag for the next start.

Imports are those of a file in the current folder. Libraries come from the project's `kscript.json`, with the versions and rights of its [lock](packages.md).

## Pipe lines into it

```sh
echo '1 + 1' | kscript shell
```

This prints `2  int`, without a prompt. A line that fails does not stop the ones after it, and the command ends with code 1. Errors go to the other stream as JSON.

## What each line does

| About | Rule |
| --- | --- |
| Check | A line that does not pass the check does not run |
| Failure | A line that fails as it runs changes no variable. A file that it wrote stays |
| Earlier lines | Never run again |
| Imported files | Are read by the line that imports them. Start the shell again after you change one |
| Same name again | `let`, `fn` and `struct` replace the earlier one |
| A changed type | Is refused with `KS_SHELL_TYPE` while a variable has a value of the old type. Set that variable to `null` first |
| Function in a variable | Is refused with `KS_SHELL_FUNCTION`, also inside a list or a map. Write it with `fn`, or import it from a file |
| `T?` that has a value | Counts as `T` in the lines after it |
| Budget | Each line has a [step budget](security.md) of its own, 50,000,000 or `--steps N`, and `--deadline` of its own. All variables together stay inside `--memory` |
| Hidden values | Show as `<hidden>`, also inside a list or a struct. A line that you type with a secret may stay in [the history](#earlier-lines-and-names) |
| Environment | `--env NAME` and [a project's own environments](settings.md) work as for a program |
| Production | The shell is a developer command. It does not run in `prod` or `production`, however that is chosen, and the production `kscript` does not have it |
| Size | A line, or a block over more lines, of more than 4 MB ends the shell with `KS_MODULE_LIMIT` |

## Earlier lines and names

At a terminal of macOS or Linux:

| Key | What happens |
| --- | --- |
| Up, Down | Earlier lines, also those of the last shells |
| Left, Right, Home, End, Backspace, Delete | Change the line |
| Tab | Completes a name of the session or a keyword, or lists those that fit. With no name before it, it indents. Not after a `.` |

The last 1,000 lines stay in `shell-history` in KScript's own folder (`KSCRIPT_HOME`, else `~/.kscript`), which only you can read.

⚠️ Left out of that file, and gone when the shell ends: a line or block that begins with a space, or that says `password`, `secret`, `hidden`, `reveal`, `token`, `credential`, `apikey`, `api_key`, `env(` or `setting`. That is a guess by words. A secret that you type in another line is kept, so begin such a line with a space. A link or anything but a file in that place is left alone, and nothing is kept.

With `TERM=dumb`, where output goes elsewhere and on Windows the system reads the line. Windows has arrows and history of its own for one shell.
