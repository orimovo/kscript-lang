# KScript quickstart

A compact guide for people and coding agents. `kscript docs --quickstart` prints it with the installed libraries. `kscript docs` serves the full [guide](guide.md) and library reference on this computer.

## Syntax in one screen

| Write | Meaning |
| --- | --- |
| `let total = 3` / `var count = 0` | Immutable and reassignable bindings. No `$`, no semicolons |
| `fn add(a: int, b: int): int => a + b` | A function. Use a block body with `return` for several statements |
| `"Hi {name}"` / `'raw {text}'` | Double quotes interpolate. Single quotes keep braces literally |
| `text.length` / `text->upper()` | `.` reads a property. `->` calls a method |
| `xs->push(4)` / `s->trim()` | On its own line, a method that gives back the same type updates its `var`. Copies keep their value. In an expression it only returns the new value |
| `let last = xs->pop()` | Removes the last item of a `var` list and gives it |
| `if a and not b { }` | Use `and`, `or` and `not` |
| `for i in 0..3 { }` / `for x in xs { }` | The range end is exclusive |
| `type Seats with [int] { min: 1 }` | A refined type checks every value that enters it |
| `enum Period { monthly, yearly }` | A named set of values. A typed parameter accepts `monthly` |
| `throw Billing "Unpaid"` / `catch Billing as e` | Named errors. Calls fail instead of returning an error value |
| `fn main(name: string, loud: bool = false) { }` | Takes the words typed after the file's name, checked by type: `kscript hello.kscript Joan --loud`. Returning an `int` sets the exit code |
| `import "./pricing.kscript" as pricing` | Imports need an alias. Use `export` to share a declaration |
| `GBP12.50`, `"a@b.co"` as `email` | Native types for money, email, uuid, ip, semver and more |

## A runnable app

Save this as `main.kscript` and run `kscript main.kscript`.

```kscript
type Seats with [int] { min: 1, max: 1000 }
enum Period { monthly, yearly }

fn total(price: money, seats: Seats, period: Period): money {
    let subtotal = price * seats
    if period == Period.yearly => return subtotal * 12
    return subtotal
}

let buyer: email = "Joan@Example.COM"
let seats: Seats = 3
var names = ["ada", "joan"]
names->push("lin")
echo "{buyer.domain} owes {total(GBP12.50, seats: seats, period: monthly)}"
echo names->map(fn(n) => n->upper())->join(", ")
```

It prints `example.com owes GBP37.50` and then `ADA, JOAN, LIN`. Set `seats` to `0` and `kscript check main.kscript` reports the refinement before anything runs.

## Ask and answer

⚠️ Needs a KScript newer than 0.16.0. Run `kscript lib add kscript/terminal@rc` first.

```kscript fragment
import "kscript/terminal" as terminal

let name = terminal.ask("What is your name?")
let cups = terminal.askInt("How many cups?", default: 1, min: 1, max: 6)
if terminal.confirm("Make {cups} for {name}?") => echo "Coming up."
```

Your own script needs no permission to ask. There is also `password`, `choose` and `chooseMany`. Answers can come from a pipe: `kscript tea.kscript < answers.txt`.

## Common mistakes from PHP or Go

| Habit | In KScript |
| --- | --- |
| `$name`, `;` at line ends | Plain names. One statement per line |
| `&&`, `\|\|`, `!` | `and`, `or`, `not`. The compiler suggests the keyword |
| `strtoupper($s)`, `strings.ToUpper(s)` | `s->upper()` |
| `ucwords($s)`, `strings.Title(s)` | `s->title()` |
| `count($xs)`, `len(xs)` | `xs.length` |
| `$xs[] = 4`, `append(xs, 4)` | `xs->push(4)` |
| `if err != nil { return err }` | Let the error propagate, or `try { } catch Name as e { }` |
| Validating input by hand | Declare a refined or native type and annotate the binding |
| `"Hello $name"`, `fmt.Sprintf` | `"Hello {name}"` |
| Global packages and `go get` | `kscript lib add kscript/NAME`, then `kscript lock main.kscript` |

## Next steps

- [Read and change files](storage.md) in folders that you allow with `--read`, `--write` and `--edit`.
- `kscript make app shop --fullstack` creates a [site that saves](scaffolding.md#a-site-that-saves). `kscript make --list` shows generators.
- `kscript describe kscript/NAME --json` lists a library's exports, doc comments and required grants.
- `kscript check FILE --json` reports diagnostics with stable codes and byte spans.
- Read the [language chapter](language.md), [native types](native-types.md) and [packages](packages.md). Browse the [shop example](../examples/shop/main.kscript) in the repository.
- `kscript make app site --api` lists its route files in a `bootstrap { }` block in `main.kscript`. See [bootstrap](language.md#bootstrap-and-project-folders).
