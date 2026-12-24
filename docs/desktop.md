# Windows on your desktop

A script can open a window with buttons, fields and lists that look like the system they run on: macOS, Windows or Linux.

```kscript fragment
import "kscript/desktop" as ui

fn counter(count: int): ui.Element => ui.column([
    ui.title("Counter: {count}"),
    ui.text("{count}", size: 32, align: "center"),
    ui.button("Add one", fn() => count + 1, primary),
    ui.timer(1s, fn() => count + 1),
])

echo ui.window("Counter", 0, counter, width: 320, height: 200)
```

```sh
kscript lib add kscript/desktop@rc
kscript counter.kscript
```

The function draws a state. A click returns the next state, and the window is drawn again. After closing, the last count is printed.

⚠️ This needs a library release with the window program, and there is none yet. Until then [build it](https://github.com/orimovo/kscript-libraries/tree/main/desktop) and add `--service desktop=/absolute/path/to/kscript-desktop`.

## Everyday tasks

| You want to | Write |
| --- | --- |
| Close from a button | `ui.button("Done", fn() => ui.close(notes))` |
| Ask before you delete | `ui.confirm("Remove all?") ? [] : notes` in a handler |
| Open a second window | `ui.window(...)` in a handler. It returns the last state of that window |
| Save a file from a button | `io.replaceText("note.txt", text)` in a handler, and run with `--edit notes` |
| Run a program from a button | `process.run(args: ["--version"])` in a handler, and run with `--exec /path/to/it` |
| Use a database or an HTTP client | Their packages as in any script, and `--service /path/to/kscript-services` |
| Show 100,000 rows | `ui.column([ui.list(rows.length, fn(at) => ui.text(rows[at]))], scroll)` |

The [guide of the package](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-desktop/README.md) has every element, the layout, styles and what a window can hold.

## How long it runs

| What | Limit |
| --- | --- |
| Waiting for the person | None |
| One click, one tick, one drawing | 50,000,000 steps |
| The whole run | None, unless you give `--deadline SECONDS` |

A handler that fails, or takes too many steps, shows a message in the window. The window stays open with the state it had.

## Who may do what

| Who | What they grant |
| --- | --- |
| You, when you run a script | Files, programs and services, with the flags above. A window needs no flag |
| Your `kscript.json` | Nothing for the window. `"handlers": true` for a library that runs functions of yours |
| The library release | Which window program may start, by its digest |

A handler can do what your script was allowed to do, and nothing more. The window package has no right to files or programs of its own. The [exact rules](security.md#a-librarys-own-program) are in the security chapter.

| Problem | Answer |
| --- | --- |
| `KS_PROGRAM` | There is no window program for this system. Check the network, or give one with `--service desktop=PATH` |
| `KS_CATALOG` | The program was not the one of the release, and did not start. Run the command again to get it again |
| `KS_GRANT` for `kscript/desktop` | A library passes the window a function that needs a right. The message says which line to add to `kscript.json` |

A web worker cannot open windows.
