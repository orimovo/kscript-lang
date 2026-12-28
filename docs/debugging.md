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

## Find the slow function

`kscript run FILE --timings` runs the file and then lists up to 20 functions on standard error: the time in each, the time in it and what it called, and how often it was called. The line above the list says how long it took to load, compile and run. It takes the options of a run, such as `--read`. A timed run is slower than a plain one.

`--trace run.json` writes the load, the compile and each call to a file that [Perfetto](https://ui.perfetto.dev) and [speedscope](https://www.speedscope.app) open. It keeps the first 100,000 calls. The file must end in `.json`. An earlier trace is replaced; a link or any other file is refused.

| To time | Do this |
| --- | --- |
| A check | `kscript check main.kscript --timings` says how long loading and compiling took |
| Tests | Each case says its milliseconds in [the JSON and JUnit reports](testing.md) |
| A running site | While you develop, each request of your own computer gets a line such as `GET /books 200 3 ms`. `"http": {"log": "requests"}` gives [a log line with `ms`](#read-the-log-of-a-server) for every other one |

These switches are in the developer CLI.

## Run again after a save

`kscript run main.kscript --watch` starts the program again after each saved `.kscript` file or `kscript.json` of the project, also while it still runs. Ctrl+C stops, and the `finally` blocks of the program have [their time](language.md#ctrlc). A save ends the running program at once. It is for development, so `--env prod` refuses it. A site that [`kscript serve`](http.md) runs needs no switch: it takes over a saved change by itself.

## Print values

```kscript
let order = {id: 7, lines: ["tea", "milk"]}
echo order
echo "order {order.id} has {order.lines.length} lines"
```

Hidden values print as `<hidden>`, so secrets do not reach your terminal. To try a line without a file, use [the shell](shell.md).

## Write a log

[kscript/log](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-log) writes one line to standard error for each thing worth knowing. It needs no right.

```kscript
import "kscript/log" as log

log.info("book saved", {id: 4, took: 12ms})

let db = log.named("db")->with({table: "books"})
db->warn("slow query", {took: 2s})

try {
    throw Conflict "row 7"
} catch err {
    log.error("not saved", {type: err.type, message: err.message})
}
```

At a terminal it is text, with the time in UTC. Everywhere else each line is one JSON object:

```text
09:12:03Z INFO  book saved id=4 took=12ms
09:12:03Z WARN  [db] slow query table=books took=2s
09:12:03Z ERROR not saved message_="row 7" type=Conflict
```

```json
{"time":"2026-12-24T09:12:03.121Z","level":"warn","message":"slow query","logger":"db","table":"books","took":"2s"}
```

| Option of `kscript run`, `kscript serve` and a built program | Values |
| --- | --- |
| `--log-level` | `debug`, `info`, `warn`, `error`. `info` when left out |
| `--log-format` | `text`, `json` |
| `--log-file` | A file the lines are added to, in place of standard error. A new one is for its owner alone. JSON unless you ask for text. It is not rotated: the server keeps it open. For lines of your own that start a new file, use [`io.appendRotating`](storage.md#change-files) |

A project can set the level and the format for `kscript run` and `kscript serve`, and for one environment:

```json
{"log": {"level": "warn"}, "environments": {"staging": {"log": {"level": "debug", "format": "json"}}}}
```

An environment's entry takes the place of the project's, key by key, and a flag wins over both. There is no key for a file: only `--log-file` names one. The key `send` is [below](#send-error-lines-on). A built program reads its flags only.

## Send error lines on

`log.send` names a function of the entry file that gets each line at level `error`: your own `log.error` and the line of a request that failed, also one that no `catch` saw.

```json
{"log": {"send": "reportError"}}
```

```kscript service
import "kscript/mail" as mail

export fn reportError(line: string): bool {
    let sent = mail.compose(to: "ops@example.com", subject: "An error", text: line)->send()
    return sent.accepted
}
```

The line is JSON, whatever `--log-format` says.

| About | Rule |
| --- | --- |
| Off | Unless a name is there. Only the application's `kscript.json` is read, and a library cannot set `log` |
| Rights | Those the run was started with |
| Replies | None waits for the function, and none is changed by it. It runs on a thread of its own, one line at a time |
| Limits | 10 seconds for a line, never past the `--deadline` of the run, 100 lines in wait and 60 in a minute. What is more is not given to it, and stays in the log. A script that ends waits 10 seconds for the lines that wait. A program that the function still runs then ends, and it starts no other |
| Its own lines | What the function logs is written, and not given to it again |
| A call to its own site | A function that asks its own site can fail a request there, which gives it a line again, up to 60 in a minute |
| A failure in it | One `NOTE` on standard error, with the code |
| `echo` in it | Not for output: `kscript run` drops it, and a built program prints it among its own. Use `kscript/log` |
| `kscript serve` | Needs the function. It keeps the one it started with: restart after you change it |
| `kscript run` | Gives the lines of a script that has the function. The failure that stops a script is no log line |
| Start | The function's thread runs the program again for each line and goes to the function at once, so it sees no `var` of your script |
| A built program | Does the same, fast or `--native`, with the name of the environment it was built for. Give it the rights as for any run |
| Cost | A `--native` build grew by about 110 KB for a small program with no other right. A fast build did not grow |

| About | Rule |
| --- | --- |
| Hidden values | Written as `<hidden>` |
| Line ends and control characters | Escaped, so no value can start a line of its own or move the cursor |
| Length | 16 KiB. A longer line ends early with `"cut":true` |
| Fields `time`, `level`, `message`, `logger`, `cut` | They are the logger's own. Yours gets an underscore after its name, as `message_` above. A log line never stops the program |
| Loggers `http` and `schedule` | They are KScript's own. Yours is written `http_` |
| A message with `=` or `"`, or that begins with `[` | In quotes at a terminal, so it does not read as a field |
| A test | Prints none of them. `log.entries()` gives them as values |

## Read the log of a server

A request that fails is one line of the same kind: one that no answer came out of, or one answered with 500 or more.

```json
{"time":"2026-12-24T09:12:03.120Z","level":"error","message":"request failed","logger":"http","method":"GET","status":500,"error":"KS_INDEX","at":"src/books.kscript:14","calls":["src/main.kscript:4"],"ms":3}
```

| Field | Is |
| --- | --- |
| `route` | The pattern of the route and not the address, when the program has routes |
| `error` | The type of a thrown error, such as `OutOfStock`, or the code of any other failure. `kscript explain KS_INDEX` says more |
| `at`, `calls` | Where it failed, then up to 8 calls that led there. A program built with `--no-places` has neither |
| `method` | Left out for a word that HTTP does not name |
| `status` | Left out when the visitor already had an answer |
| `ms` | How long the request took |

`"http": {"log": "requests"}` in `kscript.json` adds a `request answered` line at level `info` for every other request.

It never holds the address, a header, the body or the message of an error, because a visitor can put a secret there. One exception: while you develop, a request of your own computer also has `path` and `message_`.

## Step through in the terminal

```sh
kscript debug main.kscript
```

```text
main.kscript:1  <main>  let total = price(3)
> break 9 if n > 2
It stops at main.kscript:9.
> continue
main.kscript:9  price  return n * 500
> print n * 500
1500
```

It runs the file and stands at the first statement. To run until a line instead, name it:

```sh
kscript debug main.kscript --break 9 --break lib/tax.kscript:3
```

The script's own words and the rights follow the file, as in `kscript run main.kscript notes.txt --read data`.

| Type | Short | It does |
| --- | --- | --- |
| `break 12`, `break lib/a.kscript:3`, `break 12 if n > 5` | `b` | Stops there |
| `break` | | Lists where it stops |
| `clear 12`, `clear all` | | Does not stop there any more |
| `continue` | `c` | Goes on to the next stop, or to the end |
| `step` | `s` | The next statement, also into a function |
| `next` | `n` | The next statement of this function |
| `out` | `o` | Goes on until this function returns |
| `print order.total` | `p` | Shows a value, or [what comes of an expression](#ask-while-paused) |
| `names` | | Shows every name here and its value |
| `where` | `w` | Shows the calls that led here |
| `list` | `l` | Shows the lines around this one |
| `pause` | | Stops a running program |
| `help`, `quit` | `h`, `q` | |

Enter alone repeats `step`, `next` or `continue`. It stops by itself where an error is thrown that nothing catches. The exit code is that of the program, and 0 after `quit`. With words from a pipe, each waits for the next stop.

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
| Names, fields, indexes and operators | Assignments, `->push` and other changes (`KS_DEBUG_EFFECT`) |
| Built-in methods that leave their value alone | Files, network, time and other host calls (`KS_DEBUG_EFFECT`) |
| A function that only reads, such as `tax(price)` | A function that prints, asks the host, keeps values between calls or runs in parallel (`KS_DEBUG_EFFECT`) |
| Lambdas inside such a call | Comparing, measuring or revealing a hidden value (`KS_DEBUG_HIDDEN`) |

**The debug console also calls function values**, and the functions written inside the paused one. Only what you type there does, never a watch or a hover that runs by itself. It still only reads: a function value that prints, asks the host, keeps values or reveals a hidden one is stopped when it gets there, within the same limits. A function value that takes a struct with a hidden field is refused too, even where it does not use the field.

The compiler looks at everything a function can reach, and refuses it before it runs. The message says why:

```text
> print save(order)
KS_DEBUG_EFFECT  save calls log, which prints. Only functions that just read are called while paused.
```

| Also refused | What to do |
| --- | --- |
| In a watch, a hover, a condition or a log line: a function inside another one, and a function value of the program such as a parameter `f` | Type it in the debug console, which may call both |
| A variable of the script together with one of the function you are in | Ask for each by itself |

Hidden values print as `<hidden>` in every panel and log message, and bytes as `bytes (3)`. A question has up to 1,024 bytes, 100,000 steps, one second and 32 MB of its own.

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

## Use another editor

```sh
kscript debug --env dev --read data --connect 127.0.0.1:5432
```

It speaks the Debug Adapter Protocol over standard input and output. Send `initialize`, then `launch`. Rights stand on this command line only: a `launch` that asks for one is refused with the command to use. `cwd` and `environment` have to match how the command was started.

## What the debugger cannot do

| Limit | What to do |
| --- | --- |
| Rights for the public network, more than one worker, or asking a person in a terminal | Use `kscript serve` or `kscript run` |
| Change a value while paused | Edit the script and start again |
| Pause inside one host call, such as a long download | It pauses at the next statement |
| Stop inside the function of a button or another part of a [window](desktop.md) | Call the function from the script itself while you look at it |
| Fetch the window program | Start it with `--service desktop=/absolute/path/to/kscript-desktop` |
| Production and CI are refused (`KS_DEBUG_ENVIRONMENT`) | Use `--env dev`, which is what it takes by itself, or `--env local` |
| No debugger in a CLI built without it (`KS_DEBUG_UNAVAILABLE`) | Install the developer profile |
| Log messages end after 1 MiB in a session | Add a condition to the breakpoint |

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
