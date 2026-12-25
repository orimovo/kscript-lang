# Native types

[Plan](../README.md) · [Language](language.md) · [Packages](packages.md)

A native type gives a value meaning. Preserve the [existing catalogue](https://github.com/orimovo/kscript/blob/master/docs/types.md) and its observable behaviour even if storage changes. Inventory package-provided types as well as the core registry. The examples below are a subset.

```kscript
let address: email = " Joan.Smith@Example.COM "
echo address.local       // Joan.Smith
echo address.domain      // example.com
let price = GBP19.99
let total = price * 3    // GBP59.97
let timeout = 5m + 30s
```

Every currency in use has its own decimals: `ISK500`, `TRY12.50`, `KWD1.250`. More decimals are `KS_MONEY_PRECISION`, and a code that is no currency is `KS_CURRENCY`. Gold `XAU`, silver `XAG` and `XDR` count whole units. ⚠️ A known code with a digit after it is money, so a variable cannot be called `ALL1` or `TOP10`.

Money prints in its literal form, so `echo price` prints `GBP19.99` and a negative amount prints `-GBP19.99`. The printed text is valid source and converts back to the same value. A float prints with a decimal point, so `GBP12.amount` prints `12.0`.

A duration needs a unit. `let d: duration = 5` is a `KS_TYPE` error. Write `5s`. One rule decides which declared types accept text: text converts only to a type whose literal is written as text. That covers `string`, `handle`, `email`, `uuid`, `filePath`, `money`, `duration` and the checked types below. So `let m: money = "GBP1.50"` and `let d: duration = "5m"` work, while `let x: int = "5"` is `KS_TYPE`. Malformed text reports the type's own code, such as `KS_HANDLE`.

## Additional checked types

```kscript
let release: semver = "v1.4.2-beta.1"
let visitor: ip = "192.168.0.12"
let subnet: cidr = "192.168.0.0/24"
let key: hex = "0x00ff"
let label: slug = "order-by-id"
let port: port = 443
let address: mac = "001a.2B3C.4d5e"
echo visitor in subnet
echo release->bump(patch)
echo key->toNumber()
echo label.words->join(" ")
echo "{address} {port}"
```

The [domain tests](../tests/native.rs) check static and runtime diagnostics, completion and both execution paths. Semantic versions compare numeric components and prereleases, ignoring build metadata for loose equality. Components and hex conversion must fit checked signed 64-bit integers. IP addresses are pure values. They grant no network access. CIDR normalises host bits, supports both IP families and reports network, last address, prefix and size. IP subtraction checks family and distance. `bump` takes the word `major`, `minor` or `patch`, which the compiler checks. Only a CIDR has members: `subnet->contains(visitor)` and `visitor in subnet`. Every other checked type, including email, handle and UUID, searches its canonical text with `->includes(text)`. Ports range from 1 to 65535. Slugs use lowercase ASCII words or digits separated by single hyphens. The MAC parser accepts 12 hexadecimal digits with optional separators.

`isPrivate` says whether a connection to an address stays on this machine or a private network:

| Address | `isPrivate` | `isLoopback` | A connection reaches |
| --- | --- | --- | --- |
| `127.0.0.1`, `::1` | `true` | `true` | This machine |
| `0.0.0.0`, `::` | `true` | `false` | This machine on macOS and Linux, nothing on Windows. To listen on, they mean every interface |
| `10.0.0.1`, `169.254.169.254`, `100.64.0.1`, `fd00::1`, `fe80::1` | `true` | `false` | A private or link-local network |
| `::ffff:10.0.0.1` | As `10.0.0.1` | As `10.0.0.1` | The IPv4 address written in it |
| Any other, also `64:ff9b::a00:1`, the NAT64 form of `10.0.0.1` | `false` | `false` | The internet, or what your network turns it into |

To refuse internal targets, ask this of the address you connect to. A name can lead to another address the next time. `in`, `->contains` and `==` compare an address as written, so `::ffff:10.0.0.1` is not in `10.0.0.0/8`.

Use typed strings for these values. Unquoted forms, all upstream native list operations and CIDR iteration remain open. The [paired examples](../examples/compatibility/cases.json) cover a subset of the upstream APIs.

## Declare a native refinement today

A refinement adds checks to an existing representation. This example runs in the VM and as a standalone program. It is a shorter version of the [executable example](../examples/refinements.kscript).

```kscript
type CompanyId with [int] { min: 1 }

type Username with [handle] {
    min: 3
    max: 20
    not: [@admin, @root]
}

fn label(company: CompanyId, person: Username): string {
    return "{company}/{person.name}"
}

let raw = " @Joan "
let person: Username = raw
let company: CompanyId = 42
echo label(company, person)
```

The output is `42/joan`. The compiler validates the literal `42` and stores an integer. The conversion from `raw` normalises the handle and checks the rules once when that line executes. Calling `label` with those bindings requires no additional validation. In the [instruction listing](compiler.md#running-today), look for one `Refine` instruction and no verification loop in the function.

```mermaid
flowchart LR
    L["Literal at a typed boundary"] --> C{"Valid at compile time?"}
    C -- no --> E["Diagnostic at the literal"]
    C -- yes --> V["Canonical base value"]
    I["Dynamic input or transformed value"] --> D{"Runtime validation"}
    D -- no --> X["Stop with a diagnostic"]
    D -- yes --> V
    V --> R{"Same declaration and unchanged value?"}
    R -- yes --> U["Use directly"]
    R -- no --> D
```

| Base | Inclusive min and max | Exclusions |
| --- | --- | --- |
| `int` | Signed 64-bit value | Integer literals |
| `string` | Unicode scalar count | Exact text after conversion to string |
| `handle` | ASCII name length excluding `@` | Canonical handles, so `@ADMIN` matches `@admin` |

Use `oneOf` to allow a nonempty set of literals or `not` to exclude literals. Pick one list per refinement. Bounds apply in both cases. Values are checked after conversion to the base type, so `@ADMIN` and `@admin` match the same handle. For example, the [schema builder](../examples/blocks/model.kscript) restricts a block argument with this rule.

```kscript
export type Storage with [string] { oneOf: ["local", "remote"] }
```

**Mapping flags (F21).** A `string` refinement may start with `trim`, `lower` or `upper`. They run in that fixed order, after conversion to the base type and before every check, so `min`, `max`, `oneOf` and `not` see the mapped value and the caller receives it. `lower` with `upper`, a repeated flag and a flag on `int` or `handle` are `KS_REFINEMENT`, as is a `oneOf` or `not` literal the mapping would change (`lower` with `"Admin"`). Mapping is idempotent, so reading a stored value back gives the same result.

```kscript
type Username with [string] { trim, lower, min: 5, max: 200 }
```

**Pattern (F21b).** `pattern: /[a-z0-9_]+/` on a `string` refinement must match the whole mapped value. It is the literal of a [regular expression](#regular-expressions), with the same flags, engine and errors. `^` and `$` are allowed and change nothing at the ends. Text over 64 KiB fails the rule, whatever `max` says. Quoted text, `pattern: "[a-z]+"`, still works without flags. ⚠️ A pattern is a check only. No `CHECK` constraint is generated from it, because SQL regex dialects differ.

Imported libraries can use their own refinements in function signatures without a core change. Each declaration has a module-specific identity. A caller cannot satisfy another module's rules just by using the same name. The current implementation supports individual and nullable refinements. Lists of refinements, unions containing them and custom storage remain planned.

A type name is local to its file unless it is exported. An importer writes an `export type` as `lib.Type`, or lists it as in `import "lib" { Type }`.

```kscript
// postcodes.kscript
export type GbPostcode with [string] { trim, upper, pattern: /[A-Z]{1,2}\d[A-Z\d]? ?\d[A-Z]{2}/ }
```

```kscript fragment
import "./postcodes.kscript" as gb

struct Address { postcode: gb.GbPostcode }
echo Address(postcode: " sw1a 1aa ").postcode   // SW1A 1AA
```

Arithmetic and text transformations produce base values. Assigning them back to a constrained variable triggers validation. A new request, a value read back from storage or text returned by a client must be checked at the receiving boundary. A valid company number carries no proof of membership or access rights. A future UI can use the same declaration for immediate feedback while the server retains its own checks.

```sh
cargo run --locked -- describe examples/refinements.kscript
cargo run --locked -- bytecode examples/refinements.kscript
cargo test --locked --test it refinements::
```

The first two commands expose the same normalised descriptors. The [tests](../tests/refinements.rs) check rejection, byte offsets, control flow, compiler folding, reuse, module identity and editor replacements. The [matched workload](performance.md#pull-request-profiles) separates build time from execution. Reusing a checked value saves runtime work. Declaring a type alone carries no compile-time speed guarantee.

### Say what is wrong

A comma and a text after a rule is what the person who sent the value reads. `check` and `tidy` name functions of the same file, for what `pattern` cannot say.

```kscript
fn withoutSpaces(value: string): string => value->replace(" ", "")
fn free(value: string): string? => value == "admin" ? "This name is taken" : null

type Username with [string] {
    tidy: withoutSpaces
    lower
    min: 3, "Use at least 3 characters"
    pattern: /[a-z0-9_]+/
    check: free
}

fn join(input: string): string {
    let name: Username = input catch Type => return "{err.errors[0].rule}: {err.errors[0].message}"
    return "Welcome {name}"
}

echo join("J o a n") // Welcome joan
echo join("Jo")      // min: Use at least 3 characters
echo join("Admin")   // check: This name is taken
```

| Piece | Behaviour |
| --- | --- |
| Order | `tidy`, then `trim`, `lower` and `upper`, then the plain rules, then `check`. `check` does not run after a plain rule failed |
| `tidy: name` | `fn name(value: string): string`. It gives the value to use |
| `check: name` | `fn name(value: string): string?`. `null` is right, a text says what is wrong |
| Either | Takes the base of the type, so `int` for a type of `int`. One of each per type |
| Refused, `KS_TYPE` | Another signature, or a function that prints, throws, or reads a file, the clock, a random value or a service, also through a function it calls |
| Refused, `KS_CYCLE` | A function that checks a value of the same type |
| Limits | 100,000 steps for each call, which count for the run too |
| A literal | The plain rules are checked while you write. `check` and `tidy` run with the program, so an `export const` cannot have such a type (`KS_CONST`) |
| [`err.errors`](language.md#catchable-typed-boundary) | `rule` names the rule that failed, such as `min` or `check`. `message` is there only when you wrote one, so read it as `e->get("message") ?? "…"` |
| A hidden value | Never has the message of `check`, which could repeat the value |
| [`rule` lines](#dates-and-times) of a struct | Take a message in the same way. `rule` is then the place: `rule 1` for the first |

## Regular expressions

A pattern stands between slashes. Flags follow the last slash.

```kscript
echo "room 12"->matches(/\d+/)                      // true
echo "tea, coffee;milk"->split(/\s*[,;]\s*/)        // [tea, coffee, milk]
echo "too   many"->replace(/\s+/, " ")              // too many
echo "3 cats"->replace(/\d+/, fn(n) => "{n.text->toInt() * 2}")   // 6 cats

let due = "Due 2026-11"->find(/(?<year>\d{4})-(?<month>\d\d)/)
if due != null {
    echo due.text              // 2026-11
    echo due.groups.month      // 11
}
```

| Call on a text | Answer |
| --- | --- |
| `matches(p)` | Whether the pattern is anywhere in it. `/^…$/` asks for the whole text |
| `find(p)` | The first `Match`, or `null` |
| `findAll(p)` | A list of each `Match`, at most 10,000. One match or list holds at most 1 MiB, and counts its text again for each group |
| `replace(p, text)` | Each match replaced. The text is put in as written, so `$1` is no group |
| `replace(p, fn(m) => ...)` | Each match replaced by the text that the function returns. Any number of matches |
| `split(p)` | The parts between the matches. Parts at the ends may be empty |
| `escapeRegex()` | The text as a pattern of exactly that text |
| `toRegex()`, `toRegex("i")` | A pattern from text without slashes. A bad one throws `Type` |

| Field of a `Match` | Value |
| --- | --- |
| `text` | What matched |
| `start`, `end` | Its place in characters: `text->slice(m.start, m.end) == m.text` |
| `groups` | The named groups. `m.groups.year` is checked while compiling, and is `string?` when a match can leave it out |
| `captures` | A list. `captures[0]` is the whole match and `captures[1]` the first `( )`. One that took no part is `null` |

| Flag | Meaning |
| --- | --- |
| `i` | Either case, in all of Unicode. A letter outside ASCII never equals one inside it |
| `m` | `^` and `$` also match at each line |
| `s` | `.` also matches a new line |
| `x` | Spaces, tabs, new lines and `# comments` in the pattern are left out |

### Keep a pattern

`regex` is a type of its own for a field, a parameter, a list or a `const`. `.pattern` and `.flags` read it back, and its text and JSON form is `/pattern/flags`.

```kscript
struct Filter { name: string, pattern: regex }

let filter: Filter = '{"name":"tea","pattern":"/te+a/i"}'->parseJson()
echo filter.pattern.flags                   // i
echo "Green TEEA"->matches(filter.pattern)  // true

fn search(text: string, words: string): bool {
    return text->matches("\\b{words->escapeRegex()}\\b"->toRegex("i"))
}
echo search("I write C and Go", "go")       // true
```

The groups of a pattern in a `let`, a `const` or a call are known while compiling. A pattern from a `var`, a parameter, a field or `toRegex` can be any, so its `groups` is a map: `m.groups["year"]`.

### What a pattern may hold

| Part | Written |
| --- | --- |
| Characters | `a`, `.`, `[a-z]`, `[^,]`, `\d \w \s` and `\D \W \S`, `\n \r \t`, `\u00E9`, `\u{1F600}` |
| Letters of every language | `\p{L}` (letters and marks that act as letters), `\p{Lu}` capitals, `\p{Ll}` small, `\p{N}` numbers. `\P{L}` is all the rest. `\d`, `\w`, `\s` and `\b` know only ASCII |
| Places | `^`, `$`, `\b`, `\B`. `$` is the very end, not before a last new line |
| Groups | `(…)`, `(?:…)`, `(?<name>…)` |
| Choices and counts | `a\|b`, `*`, `+`, `?`, `{2}`, `{2,}`, `{2,3}`, and `?` after a count for the fewest |

A slash is written `\/`, or `/` inside `[ ]`. Two limits keep every match quick: no back-reference (`\1`) and no look-around (`(?=…)`). Use a group and code for these.

| Limit | Size |
| --- | --- |
| One pattern | 1,024 bytes with each slash as `\/`, 32 groups, a count of 1,000 and 1,024 places after counts are written out |
| One call | 134,217,728 characters times places, then `KS_RESOURCE_LIMIT`. Every 64 of them are one step of the run, also when nothing matches |

Matching never goes back in the text. It takes time in proportion to the text for every pattern, so `/^(a+)+$/` is as safe as any other. The first alternative that fits wins, as in Python and Go. When a group repeats and can match nothing, such as `(a*)*`, it holds what Go gives, which is not always what Python gives. [The tests](../tests/regex.rs) run on the VM and as built programs.

### Errors

| Written | Code | Said |
| --- | --- | --- |
| `/(\w)\1/`, `/[a-z/`, `/a/g` | `KS_REGEX` at the place | What to write instead |
| `"x"->matches("[a-z]+")` | `KS_TYPE` | Write it between slashes |
| `"x"->contains(/x/)` | `KS_TYPE` | Use `matches`, `find` or `findAll` |
| `m.groups.yaer` | `KS_FIELD` | The names that the pattern has |
| `->replace(/(\d)/, "$1")` | `KS_REGEX` | The function to write |
| A hidden text or a hidden pattern | `KS_HIDDEN` | Reveal it first |

## Sealed types

A `sealed type` is a string that only its declaring module can create. Use it for text another module must not forge, such as trusted HTML.

```kscript
export sealed type Html with [string] {}

export fn bold(text: string): Html {
    let safe: string = text->replace("<", "&lt;")
    return "<b>{safe}</b>"
}
```

| Rule | Detail |
| --- | --- |
| Create | The declaring module assigns a value whose static type is `string` |
| Composed methods | An interface method copied into a composing type creates none. Call a top-level function of the declaring module instead |
| Elsewhere | Literals, strings, `any`, `map` and other sealed types are `KS_SEALED` at compile time |
| Run time | A map converted to an interface with a sealed field fails like any refinement (`KS_REFINEMENT`, or `Type` under `catch`). No dynamic data ever becomes a sealed value |
| Use | It reads as a `string`. Any string operation returns a plain `string` |
| Declaration | Base `string`, no rules (`KS_REFINEMENT`) |
| Limits | A `list<T>` of a sealed type cannot be built yet. An interface holding one cannot be rebuilt from a `map` or `any`, and so cannot go into a list either, even inside the declaring module |

⚠️ The declaring module is the trust boundary: review every function that returns its sealed type. The [tests](../tests/sealed.rs) cover both backends.

## UUID values today

```kscript
let id: uuid = "3F2A8C1E9B7D4C2A8E1F0A9B8C7D6E5F"
echo id.version == 4
echo id->toString()
```

The result is `3f2a8c1e-9b7d-4c2a-8e1f-0a9b8c7d6e5f`. Typed text accepts the compact and dashed forms, optionally prefixed with `urn:uuid:`. Braces may wrap the dashed form. Versions 1–8 require the standard variant. Nil and max report 0 and 15. The catalogue exposes `.version`, `->upper()`, `->startsWith()`, `->endsWith()`, `->includes()`, `->split()` and `->toString()`. Unquoted UUIDs remain deferred.

One migration edge needs review. The pinned C# parser accepts an extra hyphen in place of a digit in `3F2-8C1E-9B7D-4C2A-8E1F-0A9B8C7D6E5F`. The new parser rejects it with `KS_UUID` to enforce the documented number of hex digits. Request a valid source identifier before migrating that value. The [tests](../tests/native_types.rs) exercise formatting, validation, diagnostics, completion and both backends.

### New IDs

```kscript
let first = uuid.new()      // at random, version 4
let second = uuid.v7()      // starts with the time, version 7
let third = uuid.v7()
echo first == uuid.new()    // false
echo third > second         // true
```

Take `uuid.v7()` for the key of a table: new rows go to the end of the index. Within one run, each is greater than the one before it, also inside one millisecond. Two workers of a server agree to the millisecond. A [test](testing.md#fix-the-time-and-the-numbers) can make both repeat. Random numbers, picks and tokens are in [kscript/random](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-random).

## Dates and times

```kscript
let due: date = "2027-01-31"
let start: date = "2026-12-24"

echo due - start               // 5w3d
echo start + 7d                // 2026-12-31
echo due > start               // true
echo "{due.year}, {due.month}, {due.day}"  // 2027, 1, 31

let at: datetime = "2026-12-24T09:12:03+01:00"
echo at + 1h30m                // 2026-12-24T10:42:03+01:00
echo at == "2026-12-24T08:12:03Z"  // true
echo at.date                   // 2026-12-24
echo at->withOffset(-5h)       // 2026-12-24T03:12:03-05:00

struct Booking {
    from: date
    until: date
    rule until >= from
}
echo Booking(from: start, until: due)->toJson()  // {"from":"2026-12-24","until":"2027-01-31"}
```

| | `date` | `datetime` |
| --- | --- | --- |
| Is | A day | A moment, with the offset of the place it was written in |
| Text | `2026-12-24` | `2026-12-24T09:12:03+01:00`, or `Z`. Milliseconds are written only when there are some |
| Now | `date.today()` | `datetime.now()`, with the offset of the machine |
| Members | `year`, `month`, `day` | Those, and `hour`, `minute`, `second`, `millisecond`, `offset`, `date` |
| `==`, `<` | Compare days | Compare moments, whatever the offset |
| `+` and `-` | Whole days: `+ 7d`. Other durations are `KS_OPERATOR` | Any duration |
| Two of them | `due - start` is a duration | The same |
| Questions | `->isPast()`, `->isToday()`, `->isFuture()` | The same |

A field, a parameter, a form and JSON take the text and check it. These are `KS_DATE`: 31 February, month 13, a datetime without an offset, a second 60, a year outside 0001 to 9999. A `date` and a `datetime` do not compare: use `at.date`.

Your own files read the clock without a right. A [package needs one](security.md#clock-and-environment). Months, patterns, holidays and cron are in [kscript/calendar](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-calendar), other places in [kscript/timezone](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-timezone).

## Web addresses

```kscript
let page: url = "HTTPS://Example.com:443/books?sort=title#top"

echo page                              // https://example.com/books?sort=title#top
echo page.host                         // example.com
echo page.query.sort                   // title
echo page->with(query: {page: 2})      // https://example.com/books?sort=title&page=2#top
echo page->with(query: {sort: null})   // https://example.com/books#top
echo page->without(query, fragment)    // https://example.com/books
echo page->join("../about")            // https://example.com/about
```

| | |
| --- | --- |
| Schemes | `http`, `https`, `ws`, `wss`, `ftp` |
| Written in one way | Scheme and host in small letters, no usual port, `..` worked out, `/` for an empty path |
| Members | `scheme`, `host`, `port`, `path`, `query`, `fragment`, `origin`. `query` is a map, where a name that comes twice has a list |
| `with(path:, query:, fragment:)` | Changes what you name. In `query`, `null` drops a name and a list writes it more than once |
| `join(link)` | What a link on that page points to. It stays on the same origin unless you give a whole address |
| `KS_URL` | A name or password in the address, a space, no host, another scheme, `//other.example` in `join`, over 8 KiB, a host such as `127.1` that only looks like a name. `join` with a link that a visitor sent fails as [`Type`](errors.md), so `catch` takes it |
| A host with other letters | Write its `xn--` form |

The error does not repeat the address, because it can hold a password. A `url` gives no right to connect.

### A link that a visitor sent

It can lead to another site, also through `join`. Compare the `origin` before you follow it or redirect to it, and redirect to the whole address. A `path` can begin with `//`, and a browser reads that alone as another site:

```kscript
error Elsewhere { }

fn next(page: url, link: string): url {
    let found = page->join(link)
    if found.origin != page.origin => throw Elsewhere "Stay on this site"
    return found
}

echo next("https://example.com/sign-in", "/books?page=2")                         // https://example.com/books?page=2
echo next("https://example.com/sign-in", "https://evil.example/") catch => "no"   // no
```

## One declaration for every consumer

Replace duplicated runtime and tooling rules with a versioned type descriptor modelled on the current [native registry](https://github.com/orimovo/kscript/tree/master/KScript.Core/Runtime/Natives). The parser, checker, runtime, optimiser, editor, schema generator and documentation consume that same contract.

1. Declare qualified identity, base type, literal forms and whether an expected type is required. Reserve core grammar tokens.
2. Specify parsing, normalisation order, validation, error location and canonical output. Fold pure deterministic literals at compile time. Apply equivalent checks at runtime to external or dynamic input.
3. Define equality, hashing, ordering, allowed text operations, iteration, operators and result types. Reject conflicting operator pairs. Preserve documented comparisons with normalised text.
4. Publish properties, methods, collection helpers, examples, completion items, encoding rules and secret handling. A text transformation that can invalidate a type returns text or revalidates.
5. Allow packages to contribute scoped types through data-only descriptors. Analysis must never execute downloaded code. Defer custom executable validation to a restricted runtime unless proven safe for constant evaluation.

## Compatibility fixtures

Every type in this table is implemented. `kscript describe` lists it under `types`.

| Family | Required cases |
| --- | --- |
| email, handle, uuid | Domain case, preserved local part, handle normalisation and malformed identifiers |
| ip, cidr, mac | Canonical round trips, IPv4 and IPv6, malformed ranges, equality and hashing |
| filePath, slug, semver, hex | Platform separators, encoding failures and representation stability |
| regex | Flags, the text form, equality and bounded execution |
| money, duration, port | Minor units, rounding, overflow, directed exchange rates, time boundaries and normalisation |

## Planned types

[Hidden fields](language.md#hidden-fields) already mask and omit a field such as `password: hidden string`. A built-in `password` type is a follow-up.

None of these exists yet. A binding such as `let c: country = "GB"` fails with `KS_TYPE`. Keep them out of examples until `kscript describe` reports them. The [language tests](../tests/language.rs) check both rules.

| Type | Required cases |
| --- | --- |
| `password` | Explicit reveal only, redacted logging, debugger previews, traces, serialisation and validation errors |
| `domain` | Canonical round trips, equality and hashing |
| `slashPath`, `mime`, `base64` | Platform separators, encoding failures and representation stability |
| `decimal` | Rounding and overflow |
| `color`, `country` | Normalisation and packed representation |

Test the base normaliser before constraints, including `@ADMIN`. Preserve refinements, joined types, factories and custom methods through interpreted and compiled execution. Validate editor filtering against the same descriptors. Passing a type check grants no file, network or database rights.

## Representation experiments

Benchmark integer minor units plus currency, packed colour, 128-bit UUIDs, address bytes and validated text with offsets. Reject any optimisation that changes precision, comparison, formatting or round trips. Specify widths, overflow and Unicode indexing before freezing binary interfaces.

Consider percentages, sizes, coordinates, distances, speed, temperature and weight after compatibility. Define dimensions, rounding and units first. Resolve `m` as minutes versus metres and decimal versus binary storage units. Reject impossible operations such as money plus distance.
