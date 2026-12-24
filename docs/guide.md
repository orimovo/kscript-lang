# Write your first KScript application

Build a small invoice calculator, check its inputs and package it as a standalone program. The [installation guide](install.md) covers Linux, macOS and Windows.

## Create a project

Open a terminal in a directory where you keep projects. Choose a fresh name for the application.

```sh
kscript --version
kscript make app invoice
cd invoice
kscript main.kscript
```

The starter prints `Hello joan`. Open the **invoice** folder in your editor so it can find `kscript.json`. For [FlowIDE](install.md#flowide-desktop), use the native KScript extension and keep the terminal in this folder.

## Define your prices

Create `pricing.kscript` alongside `main.kscript`. An exported type can limit the number of seats. The enum names the billing periods and the function returns money in the same currency as its input.

```kscript
export type Seats with [int] { min: 1, max: 1000 }
export enum Period { monthly, yearly }

export fn total(price: money, seats: Seats, period: Period): money {
    let subtotal = price * seats
    if period == Period.yearly => return subtotal * 12
    return subtotal
}
```

Replace the contents of `main.kscript` with the following program.

```kscript fragment
import "./pricing.kscript" as pricing

let buyer: email = "Joan@Example.COM"
let seats: pricing.Seats = 3
let due = pricing.total(GBP12.50, seats: seats, period: monthly)
echo "{buyer.domain} owes {due}"
```

The import is relative to this file. The alias `pricing` qualifies the type and function. The parameter type supplies the enum for `monthly`. Use `pricing.Period.monthly` if a local binding already uses that name. The email value normalises its domain and the money value keeps the price in minor currency units.

## Check and run

```sh
kscript lock main.kscript
kscript check main.kscript --locked
kscript main.kscript
```

Expected output is `example.com owes GBP37.50`. Change `monthly` to `yearly` in the call to get `GBP450.00`. Try a seat count of zero to see the type check fail, then restore it to three.

Review dependency changes before regenerating a lock. Commit the source files, manifest and lock together. A locked check catches edits to imported source.

## Add a test

Save this as `pricing.test.kscript` in the project root.

```kscript fragment
import "./pricing.kscript" as pricing

fn testAnnualPrice() {
    let annual = pricing.total(GBP12.50, seats: 3, period: yearly)
    assert(annual == GBP450.00)
}
```

Run `kscript test`. The [assertion rule](language.md#test-assertions) applies to the file containing the call. The test runner discovers files ending in `.test.kscript` and invokes zero-argument functions whose names start with `test` followed by an uppercase letter or underscore.

## Build for the current machine

```sh
kscript build main.kscript --out invoice --locked
./invoice
```

On Windows use `--out invoice.exe` and run `.\invoice.exe`. The executable includes the application runtime. The destination needs the same operating system and processor architecture. This example needs no service process, Rust installation or KScript CLI on the destination.

## Take arguments

A `main` function receives the words you type after the file's name. Save this as `price.kscript`.

```kscript
type Seats with [int] { min: 1, max: 1000 }

fn main(seats: Seats, yearly: bool = false) {
    let months = yearly ? 12 : 1
    echo GBP12.50 * seats * months
}
```

| Type | You see |
| --- | --- |
| `kscript price.kscript 3` | `GBP37.50` |
| `kscript price.kscript 3 --yearly` | `GBP450.00` |
| `kscript price.kscript 0` | `--seats needs a whole number from 1 to 1000` |
| `kscript price.kscript --help` | What the script takes |

A program built from it takes the same words. The rules are under [script arguments](language.md#script-arguments).

## Next steps

- [Ask the person who runs your script](quickstart.md#ask-and-answer) and [change files](storage.md#change-files).
- [Create a web application](packages.md#web-starter) with a local-only listener and a file read grant.
- [Explore named and optional arguments](language.md#calls-are-a-language-feature) or [define a native type](native-types.md).
- Split a project with `bootstrap {}` and handlers that declare only what they use: [bootstrap](language.md#bootstrap-and-project-folders) and [handlers by kind](language.md#handlers-by-kind).
