# Handle errors

A function reports a failure with `throw`, and a caller handles it with `catch`. Only expected failures can be caught. Faults such as dividing by zero stop the program.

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

A capital letter filters by type. A lowercase word only names the failure. `kscript check` reports `KS_CATCH` if a lowercase word looks like a type name, such as `catch custom` for `Custom`.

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
| Your own `throw` | `KS_DIV_ZERO`, `KS_OVERFLOW`, `KS_INDEX`, `KS_KEY` |
| A failed method conversion, such as `"x"->toInt()`, as `Type` | A type or refinement failure outside a typed boundary |
| A typed binding with a `catch` | Limits such as `KS_MEMORY`, and grants such as `KS_GRANT` |

A fatal failure runs no `catch` and no `finally`. Check first instead. The full list is under [fatal failures](language.md#fatal-failures).

```kscript
let totals = [10, 20]
let count = 0
echo count == 0 ? 0.0 : 30 / count
echo totals->first() ?? 0
```

## Uncaught errors

An uncaught `throw` ends the program with `KS_THROW` and exit code 3. The report points at the `throw` line. It does not print your message, so catch and `echo` it if you need to see it. [`kscript test`](testing.md#when-a-test-fails) does show it.

An application whose [settings](settings.md#when-a-setting-is-missing) are missing or wrong ends with `KS_SETTING` before its first line. That one does name every setting.

`kscript explain KS_THROW` describes any code. See [debugging](debugging.md).
