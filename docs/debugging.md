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

## Write a log

[kscript/log](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-log) writes one line to standard error for each thing worth knowing. It needs no right.

```kscript
import "kscript/log" as log

log.info("book saved", {id: 4, took: 12ms})

let db = log.named("db")->with({table: "books"})
db->warn("slow query", {took: 2s})
```

At a terminal it is text. Everywhere else each line is one JSON object:

```text
09:12:03 INFO  book saved id=4 took=12ms
09:12:03 WARN  [db] slow query table=books took=2s
```

```json
{"time":"2026-12-24T09:12:03.120Z","level":"info","message":"book saved","id":4,"took":"12ms"}
```

| Option of `kscript run`, `kscript serve` and a built program | Values |
| --- | --- |
| `--log-level` | `debug`, `info`, `warn`, `error`. `info` when left out |
| `--log-format` | `text`, `json` |

| About | Rule |
| --- | --- |
| Hidden values | Written as `<hidden>` |
| Line ends and control characters | Escaped, so no value can start a line of its own or move the cursor |
| Length | 16 KiB. A longer line ends early with `"cut":true` |
| Fields `time`, `level`, `message`, `name`, `cut` | `KS_ARGUMENT`. They are the logger's own |
| A test | Prints none of them. `log.entries()` gives them as values |

## Read the log of a server

A request that no answer came out of is one line of the same kind:

```json
{"time":"2026-12-24T09:12:03.120Z","level":"error","message":"request failed","name":"http","error":"KS_INDEX"}
```

It never holds the address, a header, the body or the message of an error, because a visitor can put a secret there.

## Step through in VS Code

1. Install the [editor extension](editor.md).
2. Open the script and click in the margin to set a breakpoint.
3. Press **F5**, or run **KScript: Debug Script**.

You can step over, into and out of calls, including into imported files. The panels show the call stack and local variables. Lists and maps expand.

The launch configuration it generates is this.

```json
{"type": "kscript", "request": "launch", "name": "Debug KScript File", "program": "${file}"}
```

## Use another debugger client

`kscript debug --env dev` speaks the Debug Adapter Protocol over standard input and output. Send `initialize`, then `launch`.

| Launch argument | Meaning |
| --- | --- |
| `program` | Absolute path to a `.kscript` file (required) |
| `stopOnEntry` | Pause at the first statement |
| `args` | A list of text: the words for the script's [`main`](language.md#script-arguments). Options of KScript are refused here |
| `locked` | Fail if the lock differs, as `--locked` does |

## What the debugger cannot do

| Limit | What to do |
| --- | --- |
| Programs that read files, connect or run processes are refused (`KS_DEBUG_HOST`) | Move the logic into its own file and debug that with sample data |
| No expression evaluation or watch expressions | Add a local variable and inspect it |
| No conditional or exception breakpoints | Set a plain breakpoint inside an `if` |
| Production and CI are refused (`KS_DEBUG_ENVIRONMENT`) | Use `--env dev` or `--env local` |
| No debugger in a CLI built without it (`KS_DEBUG_UNAVAILABLE`) | Install the developer profile |

A launch never grants file or network access. A stop offers up to 128 variables per page.

## Where a program stopped

A program names the line and every call that led to it, also after `kscript build`:

```text
KS_INDEX prices.kscript:2:12  Index out of range
  in price, called at prices.kscript:6:12
  in total, called at main.kscript:3:6
```

| Want | Use |
| --- | --- |
| More than the nearest 16 calls at a terminal | `--stack-trace`, for `kscript run` and for the built program |
| A built program without names of files and functions | `kscript build main.kscript --out app --no-places` |

A file is named from the folder of the main file, never with the path on the machine that built it. A visitor of a website sees none of this.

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
