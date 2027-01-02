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
| Case | A top-level function named `test` plus a capital letter or `_` |
| Parameters on a case | Only what [`beforeEach` or `@cases`](#set-up-make-a-table-skip) gives. Else `KS_TEST_ARGUMENT` |
| File with no cases | Its top-level statements run as one case called `script` |
| Nothing to run | `KS_TEST_EMPTY` |

A case passes when it returns. It fails on a failed assertion or any uncaught failure. The other cases still run.

## Set up, make a table, skip

```kscript test
struct Shop { name: string }
struct Trim { name: string, input: string, want: string }

fn beforeEach(): Shop => Shop(name: "Corner")

/// A shop has its name before each test.
fn testName(shop: Shop) { assert(shop.name == "Corner") }

fn trims(): list<Trim> => [
    Trim(name: "leading spaces", input: "  a", want: "a"),
    Trim(name: "trailing spaces", input: "a  ", want: "a"),
]

@cases(trims)
fn testTrims(row: Trim) { assert(row.input->trim() == row.want) }
```

| Write | It does |
| --- | --- |
| `fn beforeEach()` | Runs before every test of the file. A test with one parameter gets what it gives |
| `fn afterEach()` | Runs after every test that was not skipped, also one that failed, in a run of its own: it takes down files and rows, not values of the test. A passed test whose `afterEach` fails has failed |
| `@cases(trims)` | One test for each row that `trims()` gives, named `testTrims[leading spaces]` from the row's `name`, else `testTrims[0]` |
| `/// sentence` above a test | The report shows it, and `--filter` finds it. Above a `@cases` test, `{}` in it is the row, as in the brackets of its name |
| `test.skip("needs mail")` of `kscript/test` | The test counts as skipped, not as passed |
| `@only` above a test | Only the marked tests run, of all files. `--env ci` and `--locked` refuse it with `KS_TEST_FOCUS` |

| Limit | Detail |
| --- | --- |
| A group of tests | Is a file |
| A test with `@cases` | Takes the row only. Call a helper for what `beforeEach` would give |
| A table with no rows | `KS_TEST_CASES` |
| Cleaning up after a test | No hook. Each test starts with fresh VM state |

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

`kscript lib add kscript/test-app` lets a test open pages, follow links, press buttons and stay the same visitor. Nothing listens.

```kscript test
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

## Fill in a form and press its button

`press` sends the form as a browser does, with its hidden inputs and what the page had filled in. It works on a live component too. No script runs.

```kscript next
import "kscript/test-app" as app

fn testRename() {
    let page = app.get("/books/7/edit")
    let saved = page->press("Save", {Title: "Dune Messiah", read: true})
    assert(saved.path == "/books/7")
    assert(saved->element("p.flash")->hasClass("good"))
}

fn testSignedIn() {
    let page = app.get("/sign-in", headers: {Host: "shop.example"})
    let ann = page->press("Sign in", {Email: "ann@example.com", Password: "a fixture passphrase"})
    assert(ann->visit("/account/orders")->elements("li").length == 2)
}
```

An input is named by its `name` or its label. `reply->element(selector)` gives `.text`, `.classes` and `->attribute(name)`. To test as a chosen person, sign them in through your own page. A guest is `app.get`, and a policy is a function that you call with any user.

A test reads what a real `->dispatch` queued with [`job.fake()->collect`](https://kscript.orimovo.co.uk/docs/lib/job/) and `--temp-data`.

A site that needs `kscript-services` gets it with [`--service FILE --temp-data`](#use-files-variables-or-a-service). All calls: [kscript/test-app](https://kscript.orimovo.co.uk/docs/lib/test-app/). Only your own code asks: a package has `KS_GRANT`.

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

To replace a function of your project itself, without an interface, use `test.replace` for one case. `test.calls` lists the arguments of each call.

```kscript next
import "kscript/test" as test

fn rate(currency: string): float => throw Unexpected "the network"
fn price(amount: float): float => amount * rate("NOK")

fn testPrice() {
    test.replace(rate, fn(currency: string): float => 11.0)
    test.equal(price(2.0), 22.0)
    test.equal(test.calls(rate), [["NOK"]])
}
```

| Rule | Detail |
| --- | --- |
| What can be replaced | A function that your application declares, not one of a package and not a method. Another is `KS_ARGUMENT`. One exception: `ai.answers` of `kscript/ai`, which is there to answer `ai.fake` from a function |
| The replacement | A function with the same parameter types and result type, written out: `fn(currency: string): float => 11.0`. Another is `KS_TYPE`, or `KS_ARGUMENT` for another number of parameters |
| How long | Until the case ends. Calls in a program that the test starts are not replaced |
| `test.calls(target)` | The arguments of each call so far, 1,000 at most. A function that is not replaced is `KS_ARGUMENT` |

## Answer calls to other services

`client.fake` of `kscript/client` gives the replies. From then on the case opens no connection, so it needs no `--service`.

```kscript next
import "kscript/client" as client

fn rates(): string => client.get("https://api.example.com/rates").body

fn testRates() {
    client.fake([client.reply("https://api.example.com/rates", body: "[1]")])
    assert(rates() == "[1]")
    assert(client.sent()[0].method == "GET")
}
```

| Rule | Detail |
| --- | --- |
| A reply | `client.reply(url, body:, status:, headers:, method:)`. The whole address must match, and the method when you name one. The first that fits answers |
| A call with no reply | Fails the test with `KS_TEST_FAKE`. The report lists it under `requests` |
| `client.sent()` | Each call with `method`, `url`, `body` and `headers`. 1,000 at most in one case |
| `client.start` and `client.result` | Work: the answer is there at once. `client.retry` does not wait |
| `client.download` | Fails with `KS_TEST_FAKE`, since no fake writes a file |
| `client.jsonString` | Is no web call, so it goes to the service as always |
| Your app under `kscript/test-app` | Gets the same replies |
| Other ways out | Mail, sockets and databases are not faked here |

## Run or check a script

```kscript next
import "kscript/test" as test

fn testReport() {
    let ran = test.run("report.kscript", input: "Ann\n", args: ["--weekly"])
    test.equal(ran.code, 0)
    test.contains(ran.output, "Ann")
}

fn testSources() {
    test.equal(test.check("report.kscript"), [])
}
```

| Rule | Detail |
| --- | --- |
| `test.run(file, input:, args:)` | Gives `code`, `output` and `errors`. A question of the script goes to `errors` |
| `test.check(file)` | Each mistake with `code`, `message`, `file` and `line`. Nothing runs |
| Which files | A `.kscript` file of the same project, from the folder of the test file. A test of a library reaches the files of that library. Anything else is `KS_TEST_FILE` |
| Packages | Only your own code calls `run` and `check`. ⚠️ A function that leads to one of them, given as a value, is `KS_GRANT` as soon as a package in the test calls functions that it was given |
| Access | The flags of the test run and no other. A script of a library's own test gets none, and one that needs a flag stops with `KS_TEST_RIGHTS`. ⚠️ A script is a program: lock it first with `kscript lock report.kscript`, as for `kscript report.kscript` |
| Limits | 60 s (`KS_TIMEOUT`) and 1 MiB on each stream (`KS_VALUE_LIMIT`) |
| In the script | `clock.freeze`, `client.fake` and settings of the test do not reach it: it is its own process |

## Build a script and run it

`test.build(file)` builds a `.kscript` file of the project as `kscript build` does. It gives `code`, `output`, `errors` and `built`, which names the program. `test.exec(built, input:, args:)` runs it with the rights of the test run.

`test.cli(words, folder:, env:)` runs a command of KScript, such as `check`, `make` or `lib add`, under [tighter rules](security.md#programs-that-a-test-starts). It takes no flag that gives a right.

These need a `kscript/test` and a `kscript/clock` that offer them. The libraries repository adds the functions once a release has the host operations.

## Listen, take mail, serve the site

Each of these uses the `--listen` address of the run, so the run needs that flag and a library's own test gets none. All end with the case.

| Call | Does |
| --- | --- |
| `test.listen(replies)` | Listens and gives the address. Each connection gets the next reply, once it has been quiet for 200 ms |
| `test.mailServer()` | The same address, speaking enough SMTP for a client that uses no encryption. Set it as the mail server of the provider |
| `test.heard()` | What the listener was sent, one text per connection, or one per message of a mail |
| `test.server(file)` | Starts `kscript serve FILE` with the rights of the run and gives its address. Lock the file first: `kscript lock FILE --env dev` |
| `test.socket(path)` | A socket to a route of that site, with `test.send`, `test.receive` and `test.close`. A path, never an address |

A case's `test.server` is stopped without warning when the case ends. A lock of `kscript/shared` or `kscript/rooms` that it then held stays taken until its lease ends, and the next case of the file can find that key or room busy. [`"test": {"data": "case"}`](#a-database-for-each-test-file) gives each case data of its own.

With port 0 each gets a free port. To send requests from the test itself, the run also needs `--connect` to the same port, so name a port. ⚠️ Any program of this computer can connect while the case runs.

## Wait

`clock.sleep(time)` of `kscript/clock` waits. It needs no right, and the end of a request or of `--deadline` stops it.

## A page of tests to practise with

Save this as `practise.test.kscript`, run `kscript test practise.test.kscript`, then break a line and read what the failure says.

```kscript test
struct Item {
    name: string
    price: money
}

fn total(items: list<Item>): money {
    var sum = GBP0
    for item in items { sum += item.price }
    return sum
}

fn discounted(amount: money, percent: int): money => amount - amount * percent / 100

fn beforeEach(): list<Item> => [Item(name: "Tea", price: GBP3.50), Item(name: "Cake", price: GBP2.25)]

fn testTotal(items: list<Item>) {
    assert(total(items) == GBP5.75)
}

fn testEmptyBasket(_items: list<Item>) {
    assert(total([]) == GBP0)
}

fn rates(): list<int> => [0, 10, 100]

/// One case for each row.
@cases(rates)
fn testDiscountNeverRaises(rate: int) {
    assert(discounted(GBP8, rate) <= GBP8)
}

/// A mistake in a value can be caught and asserted on.
fn testMissingItem(items: list<Item>) {
    let name = items[5].name catch Index => "none"
    assert(name == "none")
}

/// A thrown failure is caught by its name.
fn testRefusal(_items: list<Item>) {
    let answer = refuse(-1) catch TooSmall => "refused"
    assert(answer == "refused")
}

fn refuse(n: int): string {
    if n < 0 => throw TooSmall "No negative amounts"
    return "ok"
}
```

## Planned

Not built. Each gets its own change.

| Ability | Shape |
| --- | --- |
| A terminal for a started program | `process.start(.., terminal: true)`. `process.start` itself, with `->wait`, `->stop` and `->kill`, is built: in `kscript run` without `--listen` and in tests, elsewhere `KS_START`. `->stop` and `->kill` give code 130 |

A built program has no `process.start`. A signal to a built program leaves what its `process.run` started running.

## What a part prints, and its budget

```kscript next
import "kscript/test" as test

fn banner() { echo "KScript" }

fn total(): int => [1, 2, 3]->sum()

fn testBanner() {
    test.equal(test.output(banner), "KScript\n")
}

fn testQuick() {
    test.within(fn() => total(), steps: 10000, memory: 1000000)
}
```

| Choice | Rule |
| --- | --- |
| `steps` | The test fails when the part takes more. Steps are the work of the program, so a slow machine counts the same |
| `memory` | Bytes more than the run holds. Looked at every 1,024 steps and at the end. Above it the test stops with `KS_MEMORY` |
| Time in seconds | Not offered: it would pass on one machine and fail on another |

## Fix the date and time

`clock.freeze` of `kscript/clock` holds the clock until the case ends, also for the libraries that read it. `at` is Unix time in milliseconds, and `null` goes back to the real time.

```kscript test
import "kscript/clock" as clock

fn testNewYearsEve() {
    clock.freeze(at: 1767225599000)
    assert(clock.today() == {year: 2025, month: 12, day: 31})
}
```

A provider keeps its own clock, unless it is a test build: `cargo build --features test-clock` in `services/` of kscript-libraries, then `--service FILE` with that program. It then takes the held time for its SQLite files and its own reads. PostgreSQL and Redis keep their real time. No release has the feature.

A program that a case starts while the clock is held, with `test.run` or `test.cli`, has the same time. A built program does not yet. To simulate time passing, hold it again later: `clock.freeze(at: clock.millis() + 3600000)`.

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

The case is named `example:double`. See [doc comments and attributes](blocks.md#doc-comments-and-attributes). In a package, the import name is the last part of the manifest name.

## Run some tests

```sh
kscript test                         # everything under the current folder
kscript test tests                   # one folder
kscript test price.test.kscript      # one file
kscript test tests/cart tests/pay    # several paths
kscript test --filter testAnnual     # the test of this name
kscript test --filter Annual         # every test with this text
kscript test --failed                # what failed the last time it ran
kscript test --changed               # files whose code changed, or that fail
kscript test --changed --watch       # again after each saved file
kscript test --parallel              # one process for each file
kscript test --junit report.xml      # also a report for a build server
```

| Choice | Rule |
| --- | --- |
| `--filter TEXT` | The test with exactly that name. If there is none, every test with the text in its name or `///` line |
| `--failed`, `--changed` | Need a `kscript.json`. The last run is remembered under `~/.kscript`, never in the project. The first time, all run |
| `--changed` | Runs a file again while it has a failure, and else when something it runs has changed. It looks at the test file, what it imports, `kscript.json` and the lock, and at your app when the test asks it. ⚠️ Not at data files that a test reads |
| `--junit FILE` | A new file or an earlier JUnit report, reached through no link below the tested projects or yours, or without a project that folder. Anything else is left as it is, with `KS_TEST_REPORT` |
| `--watch` | Watches the `.kscript` and `kscript.json` files of the project of each path, or of its folder. Ctrl+C stops. `kscript check --watch` does the same for a check |
| `--parallel` | As many processes as there are cores. The report is in the order of the files. ⚠️ Files that write the same folder can get in each other's way |

`kscript.json` can hold what a project always wants:

```json
{"schemaVersion": 1, "test": {"paths": ["tests"], "workers": 4, "timeout": "30s"}}
```

| Setting | Rule |
| --- | --- |
| `paths` | Folders and files below the project, run when the command names none |
| `workers` | How many processes `--parallel` starts at most, 1 to 64 |
| `timeout` | How long one test may take. It fails with `KS_TIMEOUT` |
| `data` | `file` (the default) or `case`: what `--temp-data` and `--app-data` give fresh |

A project can keep sets of these under a name, and `--set NAME` takes one in place of the others, key by key:

```json
{"test": {"paths": ["tests"], "sets": {"slow": {"paths": ["slow"], "timeout": "5m"}}}}
```

A set holds `paths`, `workers`, `timeout` and `data` only: no rights, no dependencies and no environment, which `--env` picks as before and which is never `prod` for a test. Its paths stay inside the project, also through a link, else `KS_TEST_PATH`. A name is lower case letters, digits and `-`.

Choices go after the paths and before the rights. Folder search skips hidden folders, `target`, `node_modules` and the folders of the project's dependencies. To test a library, name its folder: `kscript test libraries/text`.

## Use files, variables or a service

A test may touch nothing until the person who runs it says so. The flags are those of `kscript run`, after the paths and the choices. They hold for every test of that run.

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
| `--temp-data` | Fresh data for each case instead, with `--service` |
| `--app-data` | The [folders of the program](storage.md#folders-of-your-own-program), empty for each case and deleted afterwards. Never your own |
| `--service local` | The [service of the installed release](queues.md#the-local-queue), with fresh data for each case |
| `--exec NAME=FILE` | One [program](security.md#rights-for-a-test-run). Repeat it for more |
| `--listen 127.0.0.1:PORT` | A loopback listener |
| `--connect IP:PORT` | One loopback or private endpoint |
| `--downloads` | Lets the programs that a test starts download |
| `--jobs now` | Runs a [job where it is dispatched](queues.md#run-a-job-without-a-queue), without a service. A `job.fake()` in a test still only records |

| Not possible | Result |
| --- | --- |
| A right in `kscript.json`, `.env` or a package | No such setting |
| A public listener (`--listen-public`) | `KS_USAGE` |
| A program, listener or connection for a test of a library | `KS_GRANT` |
| Rights for an `@example` | `KS_GRANT`. It is text in a comment |

### A database for each case

With `--temp-data`, and so with `--service local`, each case and each row of a table starts with an empty database, and no other case sees what it stored.

| Rule | Detail |
| --- | --- |
| Fresh for each case | `database`, `identity`, `jobs` and `shared`, all SQLite. `crypto` is on |
| Never there | Your own configuration and data, PostgreSQL, outside addresses (`origins`), `oidc`, `desktop` and `recoveryOutbox` |
| Its price | Each case pays for its own migration |
| Share one file's data | With `"test": {"data": "file"}` in `kscript.json` the cases of a file share the data, and nothing is rolled back between them. ⚠️ A lock that a case's `test.server` held when it was stopped stays taken until its lease ends |
| Where | A folder in the temporary folder of the system that only you can open, with a copy of the program |
| Afterwards | The program is stopped and the data deleted after each file. A folder that cannot be deleted is named in a `KS_TEST_CLEANUP` notice. Ctrl-C and an ordinary `kill` delete it too. ⚠️ Nothing can after `kill -9` |
| Without `--service` | `KS_USAGE`. The [releases](https://github.com/orimovo/kscript-libraries/releases) have the program. Nothing is downloaded or searched for |

A package that reads files still needs its [`host` right](security.md#lock-dependencies) in `kscript.json`.

## Use the results

| Situation | Result |
| --- | --- |
| All pass | Exit code 0 |
| A case fails or the filter matches nothing | Exit code 1 |
| Output is piped, or `--json` is last | JSON with `cases`, `passed`, `failed`, `skipped` when there are any and, when you gave rights, `grants` with their names |
| A build server that reads JUnit | `--junit FILE` |

On a terminal `PASS`, `FAIL` and `SKIP` are coloured, as the head of a mistake is; `NO_COLOR` turns that off and `FORCE_COLOR` turns it on. `kscript --ansi` or `kscript --no-ansi`, before the command, decides instead of both. Every case has `ms`, how long it ran. A case that took a second or more says so in the list for a person, and a JUnit report has the `time` of each. A failed case has `output` and a `diagnostic` with `code`, `file`, `start`, `end`, `span`, `callSite`, `why`, `help` and, for a comparison, `left`, `right` and `operator`. After a `throw` its `message` is the reason and `calls` lists [what called it](errors.md#uncaught-errors). A `TestFailure` with `expected` and `actual` has those too. One that [asked the app](security.md#asking-the-app-of-a-test) also has `requests`: the last 100 that printed or failed. They share 64 KiB of output, and one that was cut has `outputTruncated`.

In CI, run `kscript test --env ci --locked`. `--locked` stops when `kscript.dev.lock` does not hold what the tests load, or `kscript.json` changed. Write it with [`kscript lock --tests`](packages.md#one-lock-for-a-project).

## Keep the rights in a file

`tests.json`, beside `kscript.json`, says which rights the tests of a project need, so that you do not type them each time. It gives nothing by itself: you take them with `--permit`. ⚠️ Never use `--permit` on a branch that you have not read, such as a pull request from outside on a build server. ⚠️ A shell, an interpreter or `kscript` under `exec` is every right you have.

```json
{
  "permit": {"read": "fixtures", "env": ["API_URL"], "connect": "127.0.0.1:5432"},
  "environments": {"ci": {"permit": {"connect": []}}}
}
```

```sh
kscript test --permit     # after you reviewed the file
```

| Key | Flag | Value |
| --- | --- | --- |
| `read`, `write`, `edit` | `--read`, `--write`, `--edit` | One folder inside the project |
| `env` | `--read-env` | A list of names |
| `exec` | `--exec` | A list of `NAME=ABSOLUTE_FILE` |
| `service` | `--service` | A program, or `local` |
| `listen`, `connect` | `--listen`, `--connect` | One address |
| `appData`, `tempData`, `downloads` | `--app-data`, `--temp-data`, `--downloads` | `true` |

The `permit` of the environment you name with `--env`, or of `test`, is laid over the top one key by key: a list or a value replaces it, and `[]` takes the right away. A flag that you type for a right that has one value stands in the place of the file's. The values of variables stay in your [environments](language.md) and `.env` files. [What is refused](security.md#the-file-of-rights).

## Limits and permissions

- A case reads the files of its own project without a flag, except hidden ones: a name that starts with a dot, such as `.env`, needs `--read`. Reading anything else, a variable, a connection, a listener or another program fails with `KS_GRANT`. One that asks a question fails with `KS_ASK`. Test the logic around it with [fakes](#answer-calls-to-other-services).
- `kscript test --env prod` is refused with `KS_TEST_ENVIRONMENT`.
- A search stops at 32 folder levels or 4,096 test files (`KS_TEST_LIMIT`).
- There are [`beforeEach` and `afterEach`](#set-up-make-a-table-skip), and no hook for a whole file.
