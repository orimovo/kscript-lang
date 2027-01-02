# Handle errors

A function reports a failure with `throw`, and a caller handles it with `catch`. A mistake in a value, such as dividing by zero, stops the program unless a `catch` names it.

## Throw and catch

```kscript
fn find(id: int): string {
    if id != 1 => throw NotFound "No such book"
    return "Dune"
}

echo find(2) catch NotFound => "unknown"
```

A `catch` after an expression gives a fallback value. Inside it, `err` is the failure, with `type` and `message`.

```kscript
fn find(id: int): string => throw NotFound "No book {id}"

echo find(2) catch => err.message
```

## Use a try block

```kscript
fn age(text: string): int {
    try {
        return text->toInt()
    } catch Type as original {
        throw Validation(message: "Invalid age", value: text, cause: original)
    } finally {
        echo "done"
    }
}

echo age("21")
echo age("no") catch Validation => err.message
```

`finally` runs on the way out, also after `return`. `cause` keeps the first failure.

## Choose what to catch

| Form | Catches |
| --- | --- |
| `catch => value` | Any catchable failure |
| `catch NotFound` | Only `NotFound` |
| `catch Network \| Offline as e` | Either, bound as `e` |
| `catch failure` | Everything, bound as `failure` |
| `catch err when err.type == "Validation"` | Failures that pass the test |

A misspelt name is a warning in `kscript check` and in your editor: `throw NotFuond` reports `KS_ERROR_NAME` and offers `NotFound`. An `error` that you declare under that name is never questioned.

`kscript check` also warns with `KS_CATCH_UNKNOWN` of a name that no file declares, throws or writes as a text, and that KScript does not give.

A capital letter filters by type. A lowercase word only names the failure. `kscript check` reports `KS_CATCH` if a lowercase word looks like a type name, such as `catch custom` for `Custom`.

## Catch a mistake in a value

```kscript
let xs = ["a", "b"]
let row = {name: "Ada"}
let person: any = null
let parts = 0

echo xs[3] catch Index => "none" // none
echo row["city"] catch Key => "unknown" // unknown
echo 10 / parts catch Math => 0.5 // 0.5
echo person.name->upper() catch Null => "-" // -

for text in ["4", "0", "x"] {
    try {
        echo 100->divFloor(text->toInt())
    } catch Math | Type as err {
        echo err.type
    }
}
// 25
// Math
// Type
```

| Name | Mistake |
| --- | --- |
| `Index` | No item at this position |
| `Key` | No entry with this key |
| `Limit` | Calls nested more than 1,000 deep. Only that call is refused: the steps, the memory and the deadline of the run go on counting, and a `catch` never takes those |
| `Math` | Division by zero, or a number too large for `int` |
| `Null` | A field, a method or an operator on null |

- ⚠️ Only a `catch` that names the mistake takes it, also in a list such as `Math | Key`. `catch =>`, `catch err` and `catch Error` do not, so a slip in the program is never hidden. The program then stops with its code, such as `KS_INDEX`, and the help shows what to write.
- `finally` runs for a mistake too. A `return`, `break` or `continue` out of it does not drop the mistake.
- The value has `type`, `message` and `code`. `throw err` passes it on, and [`err->where()`](#where-an-error-came-from) says where it happened.
- A change that failed leaves the list or map as it was.
- `kscript check` reports `KS_CATCH_UNUSED` for a name that nothing there can fail with.
- `error Index {}` is `KS_NAME`. The four names belong to KScript.

A visitor of a website gets a plain 500 for a mistake that nothing catches.

## Catch what goes wrong outside

These come from files and programs. A `catch` without a name takes them too.

| Name | Failure | Code when nothing catches it |
| --- | --- | --- |
| `FileNotFound` | No such file or folder | `KS_FILE_MISSING` |
| `FileExists` | The file is there already, or the folder is not empty | `KS_EXISTS`, `KS_NOT_EMPTY` |
| `Conflict` | The file changed while it was being used | `KS_FILE_CHANGED` |
| `IO` | The system refused, or the disk is full. `catch IO` also takes `FileNotFound` and `FileExists` | `KS_IO` |
| `Timeout` | A program ran longer than its `timeout:` | `KS_PROCESS_TIMEOUT` |

```kscript
import "kscript/io" as io

let notes = io.readText("notes.txt") catch FileNotFound => ""

try {
    io.writeText("report.txt", notes)
} catch IO as err {
    echo "{err.path}: {err.message}"
}
```

`err.path` is the name that the program wrote, never the full path on the disk. It is null for `Timeout`.

## Where an error came from

`err->where()` says where a caught error happened, so a log line can name the place.

```kscript
fn price(row: map): int => row["price"]

fn total(rows: list<map>): int => rows->map(price)->sum()

try {
    echo total([{price: 4}, {cost: 5}])
} catch Key as err {
    echo err->where()?.file // main.kscript
    echo err->where()?.line // 1
}
```

| Field | What it holds |
| --- | --- |
| `file` | The file, as a path in the project |
| `line`, `column` | The place in it |
| `calls` | The calls from the `catch` to that place, the nearest first. Each has `file`, `line`, `column` and `function` |

- Ask on the name that the `catch` gives. A copy of the error or a parameter with the same name does not know.
- An error that `throw err` passes on keeps its first place.
- The error itself holds no place, so none reaches its JSON or a visitor.
- A program that was built with `--no-places` answers `null`.

## Give an error its own fields

Declare the error to have its fields checked where it is thrown.

```kscript
error OutOfStock { sku: string, left: int }

fn reserve(count: int) {
    if count > 2 => throw OutOfStock "Not enough stock" { sku: "A1", left: 2 }
}

try {
    reserve(5)
} catch OutOfStock as e {
    echo "{e.sku} has {e.left} left"
}
```

Use `export error Name { ... }` to share it, and `catch lib.Name` in the importing file. The full rules are in [typed payloads](language.md#typed-payloads).

Two declarations of one name are two errors (unreleased). Your `catch GiveUp` takes your `GiveUp`. It does not take the `GiveUp` of a package, which is `catch jobs.GiveUp`.

A declaration can hold the message and the values a `throw` leaves out (unreleased).

```text
error OutOfStock(message: "Out of stock") { left: int = 0 }
throw OutOfStock
```

## Group errors into a family

`extends` makes one error a kind of another (unreleased). A `catch` of the parent takes the child too.

```text
error Storage { path: string }
error FileGone extends Storage
error UserGone extends NotFound

try {
    throw FileGone "No file" { path: "a.txt" }
} catch Storage as e {
    echo "{e.type}: {e.path}"
}
```

The output is `FileGone: a.txt`. A site answers 404 for `UserGone`, the status of `NotFound`. The full rules are in [typed payloads](language.md#typed-payloads).

## Tell a visitor of a site

Name the HTTP status in the declaration. Without it an error of your own answers 500 with no detail.

```text
error SeatTaken(status: 409, exposed)
error OutOfStock(status: http.conflict, exposed) { sku: string, left: int }
error PaymentDown(status: 503) { provider: string, retryAfter: duration }
```

| Part | Meaning |
| --- | --- |
| `status: 409` | The status of a request that ends with this error, 400 to 599. A number or a constant. Not 500, which every unknown error has, and not 405 |
| `exposed` | The visitor also gets the message and the fields. Leave it out and only the status goes out |
| `retryAfter` | A field of this name also goes out as `Retry-After`, in whole seconds. It is a `duration` or an `int` |

`throw OutOfStock "Only 2 left" { sku: "A1", left: 2 }` then answers 409:

```json
{"error": "OutOfStock", "message": "Only 2 left", "data": {"left": 2, "sku": "A1"}}
```

A browser gets the message as plain text. A `hidden` field stays out in both, and outside a request the status does nothing. See [HTTP errors](http.md#errors) for the names that have a status already.

## Put the handler on a function

```kscript
fn load(): int { throw Network "offline" }

fn cached(): int => load()
catch Network => 0

echo cached()
```

A bare `throw` inside a handler rethrows the caught failure. A type can also carry a handler for its methods. See [local functions and type-level handlers](language.md#local-functions-and-type-level-handlers).

## Handle missing values

A value that may be absent is a `T?`, not a failure. Use `??` to give a default or to throw.

```kscript
fn title(id: int): string? => id == 1 ? "Dune" : null

echo title(2) ?? "none"
echo title(1) ?? throw NotFound "No such book"
```

See [null safety](language.md#null-safety).

## Check untrusted input

A typed `let` with a `catch` turns a bad value into a `Type` failure you can report.

```kscript
type Pages with [int] { min: 1, max: 5000 }
interface NewBook { title: string, pages: Pages }

fn parse(input: map): string {
    let book: NewBook = input catch Type => return "{err.path} must be {err.expected}"
    return book.title
}

echo parse({title: "Dune", pages: 0})
```

`err.errors` lists every failing field. See the [catchable typed boundary](language.md#catchable-typed-boundary).

## What you cannot catch

| Can be caught | Stops the program |
| --- | --- |
| Your own `throw` | A method that was given the wrong kind of value |
| A failed method conversion, such as `"x"->toInt()`, as `Type` | A limit: `KS_MEMORY`, `KS_RESOURCE_LIMIT`, `KS_STEP_LIMIT`, `KS_TIMEOUT` |
| A typed binding with a `catch` | A right that was not given, `KS_GRANT` |
| [A mistake in a value](#catch-a-mistake-in-a-value), by its name | A stream or a request that ended, `KS_STREAM`, `KS_CANCELLED` |
| [A file or a program that failed](#catch-what-goes-wrong-outside) | |
| A value of the run that does not fit its type or its rule, as `Type` | |
| Amounts of two currencies that the data of a run gave, `KS_CURRENCY`, as `Type` | |

[Ctrl+C](language.md#ctrlc) runs `finally` and no `catch`. A fatal failure runs no `catch` and no `finally`. The full list is under [fatal failures](language.md#fatal-failures). Often a check says it better than a `catch`:

```kscript
let totals = [10, 20]
let count = 0
echo count == 0 ? 0.0 : 30 / count
echo totals->first() ?? 0
```

## Where a message points

A message of `check` points at the smallest piece of text that you have to change, and at its start. When nothing is there to change because something is missing, it points at the word that opened what is unfinished. The editor underlines the same text, and `--json` gives it in `span`.

| Mistake | The message points at |
| --- | --- |
| A type that nothing declares | The name of the type |
| An import that cannot be used | The quoted path. For a cycle, the message also names the other file and its line |
| A name that is declared twice | The second name. The message gives the line of the first |
| A member that an import does not have | The member |
| `foreach`, `print` or `switch` | That word. The message says `for`, `echo` or `match` |
| `if`, `while` or `for` with nothing before `{` | The `{` |
| A `match` with no arms | `match` |
| An arm without `=>` | The arm |
| A number or a text that cannot be read | Its start. The mark of an unclosed text ends with its line |
| `try` without `catch` or `finally` | `try` |
| A body or an argument that does not follow `=>` or `=` | The `=>` or the `=` |
| A function that can end without a value | Its name. The message gives the line where a path ends |

## Uncaught errors

An uncaught `throw` ends the program with `KS_THROW` and exit code 3, a mistake with its own code. The person who runs it sees the message, the line, and what called it.

```kscript
fn best(scores: list<int>): int {
    if scores.length == 0 => throw "No scores yet"
    return scores[0]
}

echo best([])
```

```text
error[KS_THROW]: No scores yet
  --> scores.kscript:2:30
  |
2 |     if scores.length == 0 => throw "No scores yet"
  |                              ^^^^^^^^^^^^^^^^^^^^^
  = called at: scores.kscript:6:6
```

| Where | What it shows |
| --- | --- |
| A terminal | As above |
| JSON (`--json`, or output that is not a terminal) | `message`, the place, and `calls`: every place with `file`, `function` and `span`, the nearest first |
| A program from `kscript build` | The code, the place and the message, then each function with the place of its call |
| A web visitor | A status only, as [HTTP errors](http.md#errors) describes |
| [The log of a server](debugging.md#read-the-log-of-a-server) | The type of the error or the code, the file, the line and the calls. Never the message |
| `kscript test` | The same as above, with [what the test printed](testing.md#when-a-test-fails) |
| A [library command](packages.md#library-commands-and-imported-methods) | The code only |

A terminal shows the nearest 16 calls. Add `--stack-trace` to see them all, also to a built program. A function that calls itself again and again is one line with its count:

```text
KS_DIV_ZERO prices.kscript:3:18  Division by zero
  in average, called at prices.kscript:9:12
  in walk, called at prices.kscript:14:5 (40 times)
  in report, called at main.kscript:6:1
```

A `Validation` with a list in `errors` also says what is wrong, one line for each place. So does JSON that [a mapping](language.md#json-mappings) reads, and [a form](language.md#read-a-form):

```text
error[KS_THROW]: The order is not valid
  = items[0].price: expected float
  = email: That address is taken
  = from, to: a rule between these fields
```

| Part | Rule |
| --- | --- |
| Terminal and built program | 16 lines, then how many more |
| JSON | `problems`, up to 64: `path` and `code`, and `expected`, `message` and `fields` if there are any. `problemsLeftOut` counts the rest |
| A value | Never shown, also not one that the failure holds. Each text is one line of at most 256 characters, and a hidden one is left out |
| A service | Tells nobody |
| `let order: Order = text->parseJson()` | ⚠️ Without a mapping only the code is shown, such as `KS_TYPE`. `parseJson() catch Type => throw Validation(message: "The order is not valid", errors: err.errors)` gives the list |

Of any other exception only `message` is shown, never the type or other fields. It is one line of at most 1,000 characters, and control characters are replaced. A [hidden value](language.md#hidden-fields) in it stays `<hidden>`. A failure that is thrown again keeps the place of its first `throw`, unless another one was thrown in between.

Every other failure, such as a division by zero, lists its calls in the same way, also in a program from `kscript build`. One that was built with `--no-places` names only its code and the number of a function.

`throw "No scores yet"` has the type `Error`, so `catch Error` and a plain `catch` handle it.

An application whose [settings](settings.md#when-a-setting-is-missing) are missing or wrong ends with `KS_SETTING` before its first line. That one does name every setting.

`kscript explain KS_THROW` describes any code. See [debugging](debugging.md).
