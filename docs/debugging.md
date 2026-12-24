# Debug a program

Start with the diagnostic, which names a code and points at the source. To watch values as a program runs, use `echo` or the step debugger.

## Read a diagnostic

```sh
kscript check main.kscript
kscript explain KS_TYPE
```

`check` finds errors without running anything. `explain` says why a code happens and what to try.

| Part of a report | Meaning |
| --- | --- |
| `KS_` code | Stable name of the problem |
| Location and caret | Where it was raised |
| `why` and `help` | The rule, and a fix to try |

Piped output is JSON with `file`, `span` and, for some failures, `callSite`: the place in your code that called into a library. `calls` lists the functions that led to the failure, the nearest first. An [uncaught `throw`](errors.md#uncaught-errors) has its message too. Put `--json` last to force it.

## Print values

```kscript
let order = {id: 7, lines: ["tea", "milk"]}
echo order
echo "order {order.id} has {order.lines.length} lines"
```

Hidden values print as `<hidden>`, so secrets do not reach your terminal.

## Step through in VS Code

1. Install the [editor extension](editor.md).
2. Open the script and click in the margin to set a breakpoint.
3. Press **F5**, or run **KScript: Debug Script**.

You can step over, into and out of calls, also into imported files. **Pause** stops a running script at its next statement.

| Panel | Shows |
| --- | --- |
| Call stack | The calls that led here, the nearest first |
| Locals | The names of this function, or of the loop you are in |
| Globals | The names and constants of the file the function is in |
| Watch, console and hover | What you ask |

The launch configuration it generates is this.

```json
{"type": "kscript", "request": "launch", "name": "Debug KScript File", "program": "${file}"}
```

## Debug a program that reads files, connects or serves pages

It needs rights, with the words of `kscript run`. List them:

```json
{
  "type": "kscript", "request": "launch", "name": "Shop",
  "program": "${workspaceFolder}/main.kscript",
  "grants": ["--read", "data", "--connect", "127.0.0.1:5432", "--listen", "127.0.0.1:8000"]
}
```

⚠️ This file belongs to the project, so it only asks. The editor shows every right with its full path, and nothing starts before you agree.

| Answer | Holds for |
| --- | --- |
| **Allow Once** | This start |
| **Always for This Folder** | The same program with exactly these rights. Not offered for `--exec`, `--service` and `--edit` |
| **Cancel** | Nothing starts |

Without a right the program starts, and pauses where it first needs one. The message names the flag to add.

| While a web page is paused | |
| --- | --- |
| The browser | Waits. No request times out because you paused |
| Other requests | Wait for this one: one request runs at a time |
| `--deadline` | Paused time does not count |

## Choose when to stop

Right-click a breakpoint and choose **Edit Breakpoint**.

| You want | Write |
| --- | --- |
| Stop when something is true | Condition `order.total > 100` |
| Stop from the fifth time | Hit count `5` or `>= 5` |
| Stop the fifth time only | Hit count `== 5` |
| Stop after the fifth time | Hit count `> 5` |
| Stop every fifth time | Hit count `% 5` |
| Print and go on | Log message `order {order.id} has {order.lines.length} lines` |
| Stop where an error is thrown | **Breakpoints** panel: **Uncaught errors** (on) or **Every thrown error** |

With a condition, only the times when it is true are counted. A breakpoint that cannot work stays grey and says why. On an empty line it moves to the next statement.

## Ask while paused

```text
order.lines->filter(fn(line) => line.price > GBP5)->length
name ?? "nobody"
"{order.id}: {order.lines.length}"
```

A question reads and never acts, so asking twice gives the same answer.

| Works | Refused |
| --- | --- |
| Names, fields, indexes and operators | A function of yours or of a library (`KS_DEBUG_EFFECT`) |
| Built-in methods that leave their value alone | Assignments, `->push` and other changes (`KS_DEBUG_EFFECT`) |
| Lambdas inside such a method | Files, network and other host calls (`KS_DEBUG_EFFECT`) |
| | Comparing, measuring or revealing a hidden value (`KS_DEBUG_HIDDEN`) |

Hidden values print as `<hidden>` in every panel and log message. A question has up to 1,024 bytes and 100,000 steps.

## Launch fields

| Field | Meaning |
| --- | --- |
| `program` | Absolute path to a `.kscript` file (required) |
| `args` | A list of text: the words for the script's [`main`](language.md#script-arguments). Options of KScript are refused here |
| `stopOnEntry` | Pause at the first statement |
| `locked` | Fail if the lock differs, as `--locked` does |
| `cwd` | A folder of the project. Without it, the folder of the nearest `kscript.json` |
| `env` | Up to 64 values, such as `{"SHOP_KEY": "test"}`. The script sees a name only with `--read-env SHOP_KEY`. Programs it starts never see them |
| `environment` | `dev` or `local` |
| `grants` | The rights to ask for. Only the VS Code extension reads it |

## Use another debugger client

```sh
kscript debug --env dev --read data --connect 127.0.0.1:5432
```

It speaks the Debug Adapter Protocol over standard input and output. Send `initialize`, then `launch`. Rights stand on this command line only: a `launch` that asks for one is refused with the command to use. `cwd` and `environment` have to match how the command was started.

## What the debugger cannot do

| Limit | What to do |
| --- | --- |
| Rights for the public network, more than one worker, or asking a person in a terminal | Use `kscript serve` or `kscript run` |
| Change a value, or call your own function while paused | Edit the script and start again |
| Pause inside one host call, such as a long download | It pauses at the next statement |
| Production and CI are refused (`KS_DEBUG_ENVIRONMENT`) | Use `--env dev` or `--env local` |
| No debugger in a CLI built without it (`KS_DEBUG_UNAVAILABLE`) | Install the developer profile |
| Log messages end after 1 MiB in a session | Add a condition to the breakpoint |

## Narrow a problem down

- Write a failing [test](testing.md) so the fault stays reproducible.
- `kscript test --filter testName` runs one case.
- `kscript describe main.kscript` lists what a file declares.
- `kscript explain main.kscript` shows its functions, types and instruction count.

## Slow or memory-hungry programs

```sh
kscript run main.kscript --gc-stats     # object counts after the run
kscript bench main.kscript              # time over nine runs
kscript run main.kscript --memory 64MB  # stay inside a budget
```

See [performance](performance.md) and the [debug library reference](https://kscript.orimovo.co.uk/docs/lib/debug/).
