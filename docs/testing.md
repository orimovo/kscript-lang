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

## When a test fails

The report shows what the test printed, the line with a caret, and both sides of the comparison.

```text
FAIL  tests/price.test.kscript  testAnnual
  | a year costs GBP110.00
error[KS_ASSERT]: Assertion failed
  --> tests/price.test.kscript:6:5
  |
6 |     assert(year == GBP120.00)
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^
  = left:  GBP110.00
  = right: GBP120.00
```

| Part | Rule |
| --- | --- |
| Both sides | For `assert(A op B)` with `==`, `!=`, `<`, `<=`, `>` or `>=`. Each side runs once. At most 2,000 characters a side |
| A `hidden` value | Never shown |
| Inside a package | The caret is on the line of your test. The place in the package comes second |
| Your own reason | `throw TestFailure "No currency"` shows the text, on one line of at most 1,000 characters. So does any other `throw` that nothing caught |
| Values in a `TestFailure` | Its fields `expected` and `actual` are shown like both sides. No other field, and no other type |
| Output | Only of a failed case, and of a passed one in JSON as before. The last 64 KiB |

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

Keep tests beside the code or in `tests/`. Import the file under test with a relative path.

```kscript fragment
import "../lib/price.kscript" as price

fn testAnnual() {
    assert(price.annual(GBP10.00) == GBP120.00)
}
```

A test belongs to the nearest folder above it with a `kscript.json`, and can import any file and any installed package of [that project](packages.md#the-folder-of-a-project).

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

A failed helper throws `TestFailure`. The report shows your line that called it and the reason. The helpers do not pass the two values yet, so use `assert(a == b)` when you want to see them. See the [library reference](https://kscript.orimovo.co.uk/docs/lib/test/).

## Ask your site for a page

`kscript lib add kscript/test-app` lets a test open pages, follow links and stay the same visitor. Nothing listens.

```kscript next
import "kscript/test-app" as app

fn testOrder() {
    let home = app.get("/")
    assert(home.status == 200)
    let books = home->follow("Books")
    assert(books.path == "/books")
    assert(books->text()->contains("Dune"))

    let added = app.post("/cart/7")
    assert(added->visit("/cart")->text()->contains("Dune"))
}

fn testGuest() {
    let guest = app.get("/account/orders", accept: "text/html")
    assert(guest.status == 303 and guest.location == "/sign-in?next=%2Faccount%2Forders")
    assert(guest->follow().status == 200)
}
```

| | |
| --- | --- |
| `reply->text()` | What a person reads, without tags |
| `reply->follow("Books")`, `reply->follow()` | Click the link with this text, or go where a redirect leads |
| `reply->visit(path)`, `reply->post(path)` | Ask as the same visitor, with the cookies until here. `app.get` is always somebody new |
| A link that is not there | The report lists the links of the page |

A site that needs `kscript-services` gets it with [`--service FILE --temp-data`](#use-files-variables-or-a-service). All calls: [kscript/test-app](https://kscript.orimovo.co.uk/docs/lib/test-app/).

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

## Fix the time and the numbers

```kscript test
fn testReminder() {
    datetime.fix("2027-02-01T09:00:00Z")
    let due: date = "2027-01-31"
    assert(due->isPast())

    datetime.advance(15h)
    assert(date.today() == "2027-02-02")
}
```

| Call | Does |
| --- | --- |
| `datetime.fix(at)` | Holds the clock at that moment, for `datetime.now()`, `date.today()` and `uuid.v7()` |
| `datetime.advance(1h)` | Moves it on |
| `random.fix("case 1")` of [kscript/random](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-random) | The numbers and IDs repeat for the same text |

They end with the case, also when it fails, and reach the program that [a request](security.md#asking-the-app-of-a-test) of the test asks. Outside a `.test.kscript` file they are `KS_TEST_ONLY`. The time of a log line, deadlines and request limits keep the real clock.

## Test what is logged

A test prints no line of [kscript/log](debugging.md#write-a-log). It reads them:

```kscript test
import "kscript/log" as log

fn testSaleIsLogged() {
    log.info("sold", {count: 3})
    let line = log.entries()[0]
    assert(line.message == "sold" and line.fields == {count: 3})
}
```

`entries()` has every level, starts empty for each case, and holds what the program that a request of the test asks logged too. It keeps 10,000 of them, and fails with `KS_RESOURCE_LIMIT` when there were more. An entry over 1 MiB has only `cut: true` as its fields.

## Give a setting another value

`settings.override(App, {port: 9000})` holds for one case, also for a `hidden` setting. Tests see the defaults, `kscript.json` and `.env.test`, and never `.env`. See [settings](settings.md#test-with-settings).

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

`--filter` matches the whole name, not part of it. Folder search skips hidden folders, `target`, `node_modules` and the folders of the project's dependencies. To test a library, name its folder: `kscript test libraries/text`.

## Use files, variables or a service

A test may touch nothing until the person who runs it says so. The flags are those of `kscript run`, after the path and the filter. They hold for every test of that run.

```sh
kscript test tests --read fixtures --write /tmp/out
kscript test --read-env API_URL
kscript test --service /absolute/kscript-services --temp-data
```

| Flag | Gives |
| --- | --- |
| `--read DIR` | Reading in one folder |
| `--write DIR` | Creating files in one folder |
| `--edit DIR` | Creating and [changing files](security.md#changing-files) in one folder |
| `--read-env NAME` | One variable. Repeat it for more |
| `--service FILE` | The [service program](https://github.com/orimovo/kscript-libraries/blob/main/services/README.md), with the configuration beside it. What a test stores stays there |
| `--temp-data` | Fresh data for each test file instead, with `--service` |
| `--app-data` | The [folders of the program](storage.md#folders-of-your-own-program), empty for each test file and deleted afterwards. Never your own |
| `--service local` | The [service of the installed release](queues.md#the-local-queue), with fresh data for each test file |
| `--jobs now` | Runs a [job where it is dispatched](queues.md#run-a-job-without-a-queue), without a service. A `job.fake()` in a test still only records |

| Not possible | Result |
| --- | --- |
| A right in `kscript.json`, `.env` or a package | No such setting |
| A listener, a connection or another program (`--listen`, `--connect`, `--exec`) | `KS_USAGE` |
| Rights for an `@example` | `KS_GRANT`. It is text in a comment |

### A database for each test file

With `--temp-data` each test file starts with an empty database, and the next one never sees what it stored.

| Rule | Detail |
| --- | --- |
| Fresh for each file | `database`, `identity`, `jobs` and `shared`, all SQLite. `crypto` is on |
| Never there | Your own configuration and data, PostgreSQL, outside addresses (`origins`), `oidc`, `desktop` and `recoveryOutbox` |
| Cases of one file | Share the data. Nothing is rolled back between them |
| Where | A folder in the temporary folder of the system that only you can open, with a copy of the program |
| Afterwards | The program is stopped and the data deleted after each file. A folder that cannot be deleted is named in a `KS_TEST_CLEANUP` notice. Ctrl-C and an ordinary `kill` delete it too. ⚠️ Nothing can after `kill -9` |
| Without `--service` | `KS_USAGE`. The [releases](https://github.com/orimovo/kscript-libraries/releases) have the program. Nothing is downloaded or searched for |

A package that reads files still needs its [`host` right](security.md#lock-dependencies) in `kscript.json`.

## Use the results

| Situation | Result |
| --- | --- |
| All pass | Exit code 0 |
| A case fails or the filter matches nothing | Exit code 1 |
| Output is piped, or `--json` is last | JSON with `cases`, `passed`, `failed` and, when you gave rights, `grants` with their names |

A failed case has `output` and a `diagnostic` with `code`, `file`, `start`, `end`, `span`, `callSite`, `why`, `help` and, for a comparison, `left`, `right` and `operator`. After a `throw` its `message` is the reason and `calls` lists [what called it](errors.md#uncaught-errors). A `TestFailure` with `expected` and `actual` has those too. One that [asked the app](security.md#asking-the-app-of-a-test) also has `requests`: the last 100 that printed or failed. They share 64 KiB of output, and one that was cut has `outputTruncated`.

In CI, run `kscript test --env ci --locked`. `--locked` stops when `kscript.dev.lock` does not list exactly what the tests use. Write that list with [`kscript lock --tests`](packages.md#one-lock-for-a-project).

## Limits and permissions

- Without a flag a case that reads a file or a variable fails with `KS_GRANT`. A connection, a listener or another program always does. One that asks a question fails with `KS_ASK`. Test the logic around it with fakes.
- `kscript test --env prod` is refused with `KS_TEST_ENVIRONMENT`.
- A search stops at 32 folder levels or 4,096 test files (`KS_TEST_LIMIT`).
- There are no setup or teardown hooks. Call a helper function at the start of each case.
