# Test your code

`kscript test` finds your test files and runs each test function. It ships with the developer profile and needs no configuration.

## Your first test

Save this as `price.test.kscript` in your project.

```kscript test
fn double(n: int): int => n * 2

fn testDouble() {
    assert(double(2) == 4)
}
```

```sh
kscript test
```

In a terminal you see one `PASS` or `FAIL` line per case, then a total.

## What counts as a test

| Rule | Detail |
| --- | --- |
| File | Ends in `.test.kscript` |
| Case | A top-level function named `test` plus a capital letter or `_`, with no parameters |
| Parameters on a case | `KS_TEST_ARGUMENT` |
| File with no cases | Its top-level statements run as one case called `script` |
| Nothing to run | `KS_TEST_EMPTY` |

A case passes when it returns. It fails on a failed assertion or any uncaught failure. The other cases still run.

## Test code from another file

Import the file under test with a relative path.

```kscript fragment
import "./price.kscript" as price

fn testAnnual() {
    assert(price.annual(GBP10.00) == GBP120.00)
}
```

## Assertions

`assert(condition)` takes one condition. It is only allowed in `.test.kscript` files. Anywhere else it is `KS_TEST_ONLY`. See [test assertions](language.md#test-assertions).

For more specific checks, add the test library.

```sh
kscript lib add kscript/test
```

```kscript
import "kscript/test" as test

fn testHelpers() {
    test.equal(2 + 2, 4)
    test.different("a", "b")
    test.contains("KScript", "Script")
    test.startsWith("KScript", "K")
    test.endsWith("KScript", "pt")
    test.near(0.1 + 0.2, 0.3, 0.001)
    test.expect(1 < 2)
}
```

A failed helper throws `TestFailure`. The report does not print the expected and actual values. See the [library reference](https://kscript.orimovo.co.uk/docs/lib/test/).

## Test failures

Catch the failure and check what you got.

```kscript
import "kscript/test" as test

fn parseAge(text: string): int => text->toInt()

fn testBadAge() {
    let age = parseAge("no") catch Type => -1
    test.equal(age, -1)
}
```

[Handle errors](errors.md) covers what can be caught.

## Replace a dependency with a fake

Describe what the code needs with an `interface`. Pass a `struct` that behaves as you want.

```kscript
import "kscript/test" as test

interface Clock { fn hour(): int }

struct Fixed {
    value: int
    fn hour(): int => this.value
}

fn greeting(clock: Clock): string => clock->hour() < 12 ? "Morning" : "Afternoon"

fn testMorning() {
    test.equal(greeting(Fixed(value: 9)), "Morning")
}
```

## Give a setting another value

`settings.override(App, {port: 9000})` holds for one case, also for a `hidden` setting. Tests see the defaults, `kscript.json` and `.env.test`, and never `.env` or your shell. See [settings](settings.md#test-with-settings).

## Test the examples in your docs

An `@example` block above a declaration runs as a test. The file is imported for you under its own name. If the file is `double.kscript`:

```kscript test
@example {
    assert(double.double(2) == 4)
}
export fn double(n: int): int => n * 2
```

The case is named `example:double`. See [doc comments and attributes](language.md#doc-comments-and-attributes). In a package, the import name is the last part of the manifest name.

## Run some tests

```sh
kscript test                         # everything under the current folder
kscript test tests                   # one folder
kscript test price.test.kscript      # one file
kscript test --filter testAnnual     # cases with this exact name
```

`--filter` matches the whole name, not part of it. Folder search skips hidden folders, `target` and `node_modules`.

## Use the results

| Situation | Result |
| --- | --- |
| All pass | Exit code 0 |
| A case fails or the filter matches nothing | Exit code 1 |
| Output is piped, or `--json` is last | JSON with `cases`, `passed` and `failed` |

In CI, run `kscript test --env ci`.

## Limits and permissions

- Tests get no grants. A case that reads a file, opens a connection or runs a program fails with `KS_GRANT`. One that asks a question fails with `KS_ASK`. Test the logic around it with fakes.
- `kscript test --env prod` is refused with `KS_TEST_ENVIRONMENT`.
- A search stops at 32 folder levels or 4,096 test files (`KS_TEST_LIMIT`).
- There are no setup or teardown hooks. Call a helper function at the start of each case.
