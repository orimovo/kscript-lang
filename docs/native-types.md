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

## A setting where a type is used

`email(domains: ["example.com"])` takes only an address of one of those domains, and `uuid(version: 4)` only a UUID of that version. Both are still an `email` or a `uuid`, on a binding, a parameter or a field. A value that breaks the setting is `KS_REFINEMENT`.

```kscript
let work: email(domains: ["example.com"]) = "joan@example.com"
echo work.domain
```

## Sets

`set<T>` is a list that holds each item once, in order. `T` is text, a whole number, a `bool`, a type of one of those, or a struct of such values, `float`, `money`, `duration`, lists and other structs; a struct with a `hidden` field or a function is refused. Structs are kept in the order of their fields, taken by name. A form field and a parameter of `main` can be a set, sent or typed as a list is. Two sets of the same items are equal, and `==` between a set and a list compares them as sets, so order and repeats in the list do not count. `->add`, `->union`, `->intersect` and `->difference` give a set back. Every other list method and `in` work as on a list. `->push`, `->insert` and writing by index are refused. A list that comes as `any` is not turned into a set, so it stays unequal. Give it a list type first.

```kscript
var tags: set<string> = ["b", "a", "b"]
tags->add("c")
echo tags
```

## Decimal

A `decimal` is an exact number of base 10, for sums that a `float` gets wrong: `let tax: decimal = 0.1`. A number written where a decimal goes is read from its digits.

| Operation | Result |
| --- | --- |
| `+`, `-`, `*`, `%` with a decimal or an `int` | Exact |
| `/` | Exact when it ends, else rounded at the 18th digit after the point, half away from zero |
| `==`, `<`, `>` | By value |
| A `float` that the program computed | `KS_OPERATOR`: convert the decimal with `->toFloat()` |
| `->round(places)`, `->toFloat()`, `->toString()` | |
| JSON | Written as text, so no digit is lost. Data may give a number or text |

It holds 34 digits, 18 of them after the point; more is `KS_OVERFLOW`. A plain `float` prints 15 significant digits, so `0.1 + 0.2` reads `0.3`; JSON keeps them all.

A value needs no quotes after a written type when its shape can be nothing else: `let site: string = https://example.com/`, `let who: email = joan@example.com`, `let v: semver = 1.2.3`, and likewise `ip`, `cidr`, `uuid`, `date` and `datetime`. It ends at a space, `,`, `;`, `)` or `}`. Anywhere else `//` starts a comment. A path keeps its quotes, as `/` starts a pattern there.

The domain of an email may be written in any language. It is kept in its ASCII form: `"joan@bücher.example"` is `joan@xn--bcher-kva.example`, so two domains that look alike never print alike. A label that mixes Latin, Greek and Cyrillic letters, or uses full-width or mathematical stand-ins, is refused. The part before `@` takes ASCII only.

Every currency in use has its own decimals: `ISK500`, `TRY12.50`, `KWD1.250`. More decimals are `KS_MONEY_PRECISION`, and a code that is no currency is `KS_CURRENCY`. Gold `XAU`, silver `XAG` and `XDR` count whole units. ⚠️ A known code with a digit after it is money, so a variable cannot be called `ALL1` or `TOP10`.

Money prints in its literal form, so `echo price` prints `GBP19.99` and a negative amount prints `-GBP19.99`. The printed text is valid source and converts back to the same value. A float prints with a decimal point, so `GBP12.amount` prints `12.0`.

A duration needs a unit. `let d: duration = 5` is a `KS_TYPE` error. Write `5s`. One rule decides which declared types accept text: text converts only to a type whose literal is written as text. That covers `string`, `handle`, `email`, `uuid`, `filePath`, `money`, `duration` and the checked types below. So `let m: money = "GBP1.50"` and `let d: duration = "5m"` work, while `let x: int = "5"` is `KS_TYPE`. Malformed text reports the type's own code, such as `KS_HANDLE`.

## Text beside a typed value

```kscript
let price = GBP9.50
echo price + "GBP 0.50"       // GBP10.00
echo 1h + "45m"               // 1h45m
echo price > "GBP 5"          // true
echo "Total: " + price        // Total: GBP9.50

let folder: filePath = "reports"
echo folder + "may"           // reports/may
echo folder + ".bak"          // reports.bak
```

| Left side | `+` with text on the right |
| --- | --- |
| Money, duration | The text is read as the same type and added. Other text stops the script, as `let m: money = text` does: write `"{price} each"` |
| Path | Text that starts with a letter or a digit is added under the path, with one `/`. No `/` is put after one, or after a drive such as `C:`. Any other text is a suffix: `folder + ".bak"` is `reports.bak`, and `folder + "_private/k.txt"` is `reports_private/k.txt`, beside the folder. Text that would add a `..` part stops with `KS_ARGUMENT` |
| Text | Joined, whatever is on the right |

`<`, `>`, `<=` and `>=` read text beside money or a duration in the same way.

Text that a person typed is read as it is written, sign and all: `price + "-GBP100"` lowers the price. Read it into a `money` of its own and check the amount first.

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

The [domain tests](../tests/native.rs) check static and runtime diagnostics, completion and both execution paths. Semantic versions compare numeric components and prereleases, ignoring build metadata for loose equality. Components and hex conversion must fit checked signed 64-bit integers. IP addresses are pure values. They grant no network access. CIDR normalises host bits, supports both IP families and reports network, last address, prefix and size. IP subtraction checks family and distance. `bump` takes the word `major`, `minor` or `patch`, which the compiler checks. Only a CIDR has members: `subnet->contains(visitor)` and `visitor in subnet`. Every other checked type, including email, handle and UUID, searches its canonical text with `->includes(text)`. Each of these writes its canonical text as a JSON string with `->toJson()`, a port too. Ports range from 1 to 65535. Slugs use lowercase ASCII words or digits separated by single hyphens. The MAC parser accepts 12 hexadecimal digits with optional separators.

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

## Dates and times

`date` is a day of the calendar. `datetime` is one moment. Both are checked wherever they come from: code, JSON, a form, a command argument or a row.

```kscript
let due: date = "2026-12-25"
let at: datetime = "2026-12-25T23:30:00-01:00"
echo "{due} {at}"                 // 2026-12-25 2026-12-26T00:30:00Z
echo due.year                     // 2026
echo at.date                      // 2026-12-26
echo due < "2027-01-01"           // true
```

| | `date` | `datetime` |
| --- | --- | --- |
| Takes | `YYYY-MM-DD`, a day that exists, years 0001 to 9999 | A date, `T` or a space, `HH:MM` with optional seconds, then `Z` or `+01:00` |
| Writes | `2026-12-25` | UTC, always `2026-12-25T10:00:00Z` |
| Members | `year`, `month`, `day` | those, `hour`, `minute`, `second`, `date` |
| Refuses | `2026-02-29` (`KS_DATE`) | A time without an offset (`KS_DATETIME`) |

⚠️ A fraction of a second is left out, so every `datetime` has one width and sorting the text is sorting by time. `year` to `second` of a `datetime` are in UTC.

Text that is only known at run time, such as a database column, is read with `toDate()` and `toDateTime()`. They take what the table takes, and other text throws `Type`, as `toInt()` does. `?->` keeps `null`.

```kscript
let row = '{"due": "2026-12-25"}'->parseJson()
echo row.due->toDate().year                 // 2026
let found = "2026-12-25"->toDateTime() catch Type => null
echo found                                  // null, a time needs its offset
```

Values compare with `<` and `==`, also with text of the same form.

### Sums with dates, and now

```kscript
let due: date = "2024-02-28"
let start: datetime = "2026-12-25T23:30:00Z"
echo due + 2d                               // 2024-03-01
echo start + 1h30m                          // 2026-12-26T01:00:00Z
echo (due - "2024-02-01"->toDate()).days    // 27.0
echo due->isPast()                          // true
echo due < date.today()                     // true
echo datetime.now() - start < 0s            // false
```

| Write | Get |
| --- | --- |
| `date + duration`, `date - duration` | A `date`. The duration is whole days, else `KS_DAYS` |
| `datetime + duration`, `datetime - duration` | A `datetime`, in whole seconds |
| `date - date`, `datetime - datetime` | A `duration`, below zero when the second is later |
| `date.today()`, `datetime.now()` | Today and this moment. They need no right |
| `->isPast()`, `->isToday()`, `->isFuture()` | Beside this moment. The value's type is written, or known from `toDate()` |

- ⚠️ A day is a day of UTC. For the day at another place use `today(offsetMinutes:)` of [`kscript/clock`](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-clock).
- A result outside the years 1 to 9999 is `KS_DATE` or `KS_DATETIME`.
- `clock.freeze()` holds them [in a test](testing.md#fix-the-date-and-time).
- A variable or an import named `date` or `datetime` hides the call.

Months, years and patterns are in [`kscript/calendar`](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-calendar), which takes the text: `calendar.parseDate(due)`. Time zone names are in `kscript/timezone`.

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

**Own messages.** `min: 3 else "Use 3 letters or more"` gives a rule your own words. A caught failure then carries `rule: "min"` and the message, see [your own message for a rule](language.md#your-own-message-for-a-rule). It runs no code.

**A bound from a constant.** `min:` and `max:` also take the name of a top-level `const` of the same file, declared above and written as one whole number, so a type, a form and a message can share a limit.

```kscript
const nameLimit = 40
type Name with [string] { max: nameLimit }
```

Use `oneOf` to allow a nonempty set of literals or `not` to exclude literals. Pick one list per refinement. Bounds apply in both cases. Values are checked after conversion to the base type, so `@ADMIN` and `@admin` match the same handle. For example, the [schema builder](../examples/blocks/model.kscript) restricts a block argument with this rule.

```kscript
export type Storage with [string] { oneOf: ["local", "remote"] }
```

**A constant by name.** `min`, `max`, `pattern`, `oneOf` and `not` may name a const, one above the type in this file or an imported one: `max: longestName`, `max: limits.longest`, `pattern: CODE`, `oneOf: sizes`. The const is written out: a whole number for a bound, a `/pattern/` or text for `pattern`, a literal or a list of literals for `oneOf` and `not`. A bound or a pattern that names anything else is `KS_SYNTAX` at the name, as is an empty list for `oneOf`, and such a list value is `KS_REFINEMENT`. `kscript make` writes no sample for a type whose rule names a const of another file.

**Mapping flags (F21).** A `string` refinement may start with `trim`, `lower` or `upper`. They run in that fixed order, after conversion to the base type and before every check, so `min`, `max`, `oneOf` and `not` see the mapped value and the caller receives it. `lower` with `upper`, a repeated flag and a flag on `int` or `handle` are `KS_REFINEMENT`, as is a `oneOf` or `not` literal the mapping would change (`lower` with `"Admin"`). Mapping is idempotent, so reading a stored value back gives the same result.

```kscript
type Username with [string] { trim, lower, min: 5, max: 200 }
```

**Pattern (F21b).** `pattern: /[a-z0-9_]+/` on a `string` refinement must match the whole mapped value. It is the literal of a [regular expression](#regular-expressions), with the same flags, engine and errors. `^` and `$` are allowed and change nothing at the ends. Text over 64 KiB fails the rule, whatever `max` says. Quoted text, `pattern: "[a-z]+"`, still works without flags. ⚠️ A pattern is a check only. No `CHECK` constraint is generated from it, because SQL regex dialects differ.

**The captured parts.** `.groups` on a value of such a type is what the pattern captured in the whole of it: with `pattern: /(?<count>\d+)(?<unit>kb|mb)/`, `size.groups.unit` of `"12mb"` is `mb`. It works on a variable and on its fields, not on the result of a call.

Imported libraries can use their own refinements in function signatures without a core change. Each declaration has a module-specific identity. A caller cannot satisfy another module's rules just by using the same name. The current implementation supports individual and nullable refinements. Lists of refinements, unions containing them and custom storage remain planned. Your own steps are [`tidy:` and `check:`](language.md#your-own-tidying-and-check).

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

The result is `3f2a8c1e-9b7d-4c2a-8e1f-0a9b8c7d6e5f`. Typed text accepts the compact and dashed forms, optionally prefixed with `urn:uuid:`. Braces may wrap the dashed form. Versions 1–8 require the standard variant. Nil and max report 0 and 15. The catalogue exposes `.version`, `->upper()`, `->startsWith()`, `->endsWith()`, `->includes()`, `->split()` and `->toString()`. Generation, unquoted UUIDs and timestamps remain deferred.

One migration edge needs review. The pinned C# parser accepts an extra hyphen in place of a digit in `3F2-8C1E-9B7D-4C2A-8E1F-0A9B8C7D6E5F`. The new parser rejects it with `KS_UUID` to enforce the documented number of hex digits. Request a valid source identifier before migrating that value. The [tests](../tests/native_types.rs) exercise formatting, validation, diagnostics, completion and both backends.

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

None of these exists yet. A binding such as `let u: url = "https://example.com"` fails with `KS_TYPE`. Keep them out of examples until `kscript describe` reports them. The [language tests](../tests/language.rs) check both rules.

| Type | Required cases |
| --- | --- |
| `password` | Explicit reveal only, redacted logging, debugger previews, traces, serialisation and validation errors |
| `url`, `domain` | Canonical round trips, equality and hashing |
| `slashPath`, `mime`, `base64` | Platform separators, encoding failures and representation stability |
| `color`, `country` | Normalisation and packed representation |

An expression in the type remains a design example. Write a function and name it with [`check:`](language.md#your-own-tidying-and-check).

```kscript fragment
type Username with [handle] {
    min: 3
    max: 20
    not: [@admin, @root]
    validate: not value.name->startsWith("_"), "Choose another username"
}
```

Test the base normaliser before constraints, including `@ADMIN`. Preserve refinements, joined types, factories and custom methods through interpreted and compiled execution. Validate editor filtering against the same descriptors. Passing a type check grants no file, network or database rights.

### What a type can be made on

A `type` is made on `int`, `float`, `string`, `handle`, `email`, `uuid`, `money`, `duration`, a list or another such type. Every check of the type runs where a value is made: a literal, a typed binding, a parameter, JSON read as the type, `fromForm` and the command line.

```kscript
type Price with [money] { min: GBP0.01, max: GBP100.00 }
type Lines with [list<string>] { min: 1, max: 5 }
type Ratio with [float] { min: -0.5, max: 1.5 }
type Wait with [duration] { min: 1s, max: 1m }
type Small with [int] { min: 1, max: 100 }
type Tiny with [Small] { max: 10 }

struct Order { price: Price, lines: Lines, wait: Wait, tiny: Tiny }

fn read(sent: map): string {
    let order: Order = Order.fromForm(sent) catch Type => return "{err.path} {err.code}"
    return "{order.price} {order.wait}"
}

echo read({price: "GBP2.00", lines: ["a"], wait: "2s", tiny: "5"}) // GBP2.00 2s
echo read({price: "GBP0.00", lines: ["a"], wait: "2s", tiny: "5"}) // price KS_REFINEMENT
```

- `min` and `max` are written as values of the base: `0.5` for a `float`, `1s` for a `duration`, `GBP1.00` for `money`. `0` needs no unit. A `money` bound names a currency, and a value in another currency is refused.
- On a list, `min` and `max` count the items, and each item is checked against the item type.
- A type made on another type keeps its checks and adds its own. A type made on a hidden type is hidden.
- A `float` bound and a list length are written to JSON Schema. JSON Schema has no keyword for a bound of `money` or `duration`, so none is written.

A named bound, from a `const`, stays a whole number. A list type cannot be a parameter of `main`.

### Methods of a type

A `type` block may hold methods after its rules. `this` is the value, typed as the declared type, and a method goes wherever the type is imported (decided 1 January 2027).

```kscript
type Step with [string] {
    pattern: /^[a-z]+$/

    fn shout(): string => this->upper()
}
type Long with [Step] {
    min: 3

    fn whisper(): string => this->shout()->lower()
}

let step: Long = "walk"
echo step->shout()   // WALK
echo step->whisper() // walk
```

- Every base a `type` is made on takes methods.
- A method of the type wins over a built-in one of the base with the same name. The other built-in methods keep working.
- A type made on another type has its methods, and may declare one of the same name, which then wins for it.
- A method writes `this` as the methods of a struct do: only on a `var` of the type, and the new value keeps every rule of the type.
- A hidden type has no methods: a call on a hidden value is `KS_HIDDEN`.
- A method does not take the name of a rule, such as `min` or `check`. One file does not declare both a method and a function with `self` of the same type and name.
- The methods belong to the declared type. A value whose type is not written, such as an item of a list written in place, is its base and has none of them: write the type, as in `list<Step>`. `kscript check` warns of such a call with `KS_TYPE_LOST` where the name is a method of a type. A type's own method is chosen by the type the compiler sees; where it sees none, the built-in of that name runs, and `check` warns. A value that has been through `any`, such as parsed data, has none.

## Representation experiments

Benchmark integer minor units plus currency, packed colour, 128-bit UUIDs, address bytes and validated text with offsets. Reject any optimisation that changes precision, comparison, formatting or round trips. Specify widths, overflow and Unicode indexing before freezing binary interfaces.

Consider percentages, sizes, coordinates, distances, speed, temperature and weight after compatibility. Define dimensions, rounding and units first. Resolve `m` as minutes versus metres and decimal versus binary storage units. Reject impossible operations such as money plus distance.
