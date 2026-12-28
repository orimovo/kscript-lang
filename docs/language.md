# Language and calls

[Plan](../README.md) · [Native types](native-types.md)

## Working helper examples

The [helper script](../examples/helpers.kscript) uses text splitting, immutable updates and list chunks. Run `kscript examples/helpers.kscript`. The [tests](../tests/methods.rs) cover bounds, conversions, missing keys and completion for overloaded calls. A `list<money>` value also supports `->total()`. A nonempty list literal of money, such as `[GBP1, GBP2]`, is inferred as `list<money>`. An empty typed list returns null. Use `kscript describe` for the current receiver, name, positional argument count and return type.

Use `text->utf8Bytes()` for a `list<int>` of UTF-8 bytes. It has one item for each byte, so `'é'->utf8Bytes()` has two. Decode with `bytes->utf8Text()`. It returns null for non-integers, values outside 0 through 255 or malformed UTF-8. Empty input round-trips and embedded zero bytes are preserved.

### Bytes

`bytes` is an immutable run of values 0 to 255. `text->toBytes()` takes the UTF-8 bytes and `text->fromBase64()` returns `bytes?`: null unless the text is standard padded base64 in its one canonical spelling. A value of `bytes` has `length`, `==`, `->slice(from)`, `->slice(from, to)` (negative counts from the end), `->join(other)`, `->toBase64()` and `->utf8Text()`, which returns null for malformed UTF-8. It never becomes text on its own: assigning it to `string`, `+` with text, interpolation, `echo`, `->join()` on a `list<bytes>` and `->toJson()` are refused by the checker, or with `KS_TYPE` at run time behind `any`. JSON output takes the converted text only. Bytes get in and out as they are through:

| Way | Library |
| --- | --- |
| A file: `readBytes`, `writeBytes`, `replaceBytes`, `appendBytes` | [kscript/io](storage.md#pictures-and-other-bytes) |
| An HTTP answer, a request body, a file in a form | [kscript/http and kscript/routes](http.md#files) |
| Another server: `getBytes`, `requestBytes`, `download` | [kscript/client](http.md#files-of-other-servers) |
| A [server socket](security.md#server-sockets), once the route asks for binary messages | kscript/socket |

A file larger than 1 MiB is never read at once. It is read in parts, or the host moves it ([rules](security.md#files-from-outside)). See the [tests](../tests/bytes.rs).

JSON and base64url are built in. A type that declares its own method with one of these names keeps it. A type's own method is chosen from the static type, so an interface with its own `toJson` writes whatever that method writes. An imported extension function with one of these names on the same receiver is `KS_METHOD_AMBIGUOUS`. `text->parseJson()` reads strict RFC 8259 JSON into `null`, `bool`, `int`, `float`, text, lists and maps. Integers keep every digit or fail. Malformed input, a repeated key, a lone surrogate, more than 48 levels or an integer outside `int` all throw `Type`. In a request, so do more than 10,000 items in one container, more than 100,000 values in all and more than 1 MiB of text, so `text->parseJson() catch Type => null` handles a hostile body. `value->toJson()` writes text, numbers, booleans, lists and maps with keys in the order they were written; a function throws `Type`. A library decides how one of its maps is written with `map->jsonAs(field)`: it returns the same map, and JSON writes only that entry, or with `null` leaves the value out (an entry disappears, a list item or a lone value is `null`). `hidden` and `private` values stay out as before. A field the map does not hold is `Type`. A type check keeps the choice, unless it drops the named field. Writing to the map drops it, and so does `sortKeys`. `values()` of a record from a visitor comes in the visitor's order, so read its fields by name. `withHidden([..])` uncovers the fields you name and never an entry below them. `text->toBase64Url()` encodes the UTF-8 bytes without padding. `text->fromBase64Url()` returns `string?`: null for padding, other characters, a non-canonical ending or bytes that are not UTF-8. See the [codec tests](../tests/codec.rs). `toJson(pretty: true)` on a list, map or struct puts each item on a line of its own, two spaces a level, for reading.

Every build also gives a seeded generator that matches C# `KScript.Math` bit for bit. `seed->randomGenerator()` takes at least 32 hex characters and returns the generator as a string. A generator never changes: `randomNext()`, `randomFloat()`, `randomInt(low, high)`, `randomPick(list)` and `randomShuffle(list)` each return `{value, next}`, and `next` is the generator for the following draw. The same hosts add `exp()`, `atan2(x)`, `min(other)` and `max(other)` on numbers. Bad input throws `Type`. These are not cryptographic: never use them for secrets or tokens.

Use `n->divFloor(divisor)` for exact integer division rounded towards negative infinity. For example, `(-7)->divFloor(3)` returns −3. Zero and signed overflow produce `KS_DIV_ZERO` and `KS_OVERFLOW` respectively. `n->modFloor(divisor)` is its remainder and takes the sign of the divisor, so `(-7)->modFloor(3)` returns 2. The `%` operator pairs with truncating division instead: `-7 % 3` is −1.

Use `value->containsOnly(allowed)` to check that every Unicode scalar in a string belongs to a set of allowed characters. It is case sensitive. Empty text passes, so a required digit sequence needs `value != "" and value->containsOnly("0123456789")`.

`text->title()` starts each word with a capital and makes the rest small.

```kscript
echo "the TEA party"->title()       // The Tea Party
echo "mary-jane o'brien"->title()   // Mary-Jane O'brien
echo "3rd place"->title()           // 3rd Place
```

| Part | Rule |
| --- | --- |
| Word | A run of letters, digits and their accents. An apostrophe before a letter stays in the word: `don't` gives `Don't` |
| Names in capitals | Become small too: `NASA report` gives `Nasa Report` |
| `ß`, `ﬁ` | Have no single capital, so they stay |
| Scripts without capitals | Stay as they are |
| Receiver | Text only. An `email`, `handle` or `uuid` has no title form |

On the development CLI, replace positional booleans with the option names below. For example, `"a/b/c"->indexOf("/", false, true)` becomes `"a/b/c"->indexOf("/", last)`. Existing positional calls still work.

| Receiver and method | Options |
| --- | --- |
| Text `before`, `after` and list `indexOf` | `last` |
| Text `indexOf` | `ignoreCase`, `last` |
| Text `contains`, `startsWith`, `endsWith` and `replace` | `ignoreCase` |

```kscript
echo "archive.tar.gz"->before(".", last) == "archive.tar"
echo "xAxA"->indexOf("a", last, ignoreCase) == 3
echo "Hello"->startsWith("h", ignoreCase: true)
echo [1, 2, 1]->indexOf(1, not last) == 0
```

Use an explicit label such as `last: true` when a local named `last` is in scope. Text offsets here count Unicode scalar values. `ignoreCase` compares the small letters that `lower()` gives, so `É` matches `é`. It goes letter by letter: `ß` does not match `SS`, and `İ` matches only itself. A database query with `ignoreCase` still folds A to Z only, as the database does. Map keys are strings. A [map keeps them in the order they were written](collections.md#maps), and `==` does not look at it.

A built-in parameter can also take one contextual word, as an [enum parameter](#contextual-enum-members) does. `version->bump(part: major | minor | patch)` accepts `v->bump(minor)`, `v->bump(part: minor)` or the string `"minor"`. The compiler rejects any other word or string literal with `KS_ARGUMENT`. A string value is checked when the call runs. An existing binding wins over the word. `kscript describe` lists these words under `methodWords`.

### Values and operators

| Rule | Example |
| --- | --- |
| Numbers compare by value, inside lists and maps too. `===` also compares types | `[1] == [1.0]` and `[1, 2]->contains(1.0)` are true |
| A float always prints a decimal point. `floor`, `ceil` and `round` return `int` | `6 / 2` prints `3.0`. `7.5->floor()` is the `int` 7 |
| `.length` is the size of text, a list or a map, even when the map stores a key named `length`. Read that key with `m["length"]`. A declared record or class field named `length` is still read as the field. There is no `->length()`. `->count(f)` counts the items that match a predicate | `{a: 1}.length` is 1. `{length: "x"}.length` is 1. `[1, 2, 3]->count(fn(x) => x > 1)` is 2 |
| `in`, `not in` and `contains` test membership. `has` tests a map key | `2 in [1, 2]`, `{a: 1}->has("a")` |
| `+` joins text with text. It never converts a number. Use interpolation | `"a" + 1` is `KS_OPERATOR`. Write `"a{1}"` |
| [Text added to a typed value](native-types.md#text-beside-a-typed-value) is read as that type, or joins a path | `GBP9.50 + "GBP 0.50"` is `GBP10.00` |
| `**` binds tighter than a minus before it, as in maths | `-2 ** 2` is `-4`, `(-2) ** 2` is `4` |
| A minus before a number belongs to it before `->` or `.` | `-5->abs()` is `5`, `-x->abs()` is `-(x->abs())` |
| A missing map key fails with `KS_KEY` for `m.b` and `m["b"]`. `m->get("b")` returns null | A list position out of range stays `KS_INDEX` |
| `take`, `skip` and `repeat` reject a negative count with `KS_ARGUMENT` | `[1, 2]->take(0)` is `[]` |
| Core type names are those `kscript describe` lists. `text` and `number` are not aliases | Write `string`, and `float` or `int` |

Only a CIDR has members, so `cidr->contains(ip)` and `ip in cidr` test membership. The text search on other native types is `->includes(text)`. See [native types](native-types.md).

## Keep the distinction between data and operations

```kscript
let users = [
    {name: "Ann", active: true, createdAt: 3},
    {name: "Bob", active: false, createdAt: 1},
    {name: "Cy", active: true, createdAt: 2},
]
let names = users
    ->filter(.active)
    ->sortBy(.createdAt, descending)
    ->map(.name)
echo names
```

A dot reads a property. An arrow calls a method. The example prints `[Ann, Cy]`. The punctuation communicates intent and carries no performance target.

### Function values and callbacks

A list's `filter`, `map` and `sortBy` take a function of one value. `filter` keeps the items for which it returns `true`. `sortBy` orders the items by the key it returns, with a stable sort. Add the `descending` option to reverse the order. Keys must be comparable with each other, or the call fails with `KS_TYPE`. A typed list such as `list<int>` keeps its type through `filter` and `sortBy`.

Pass the function in any of these forms.

| Form | Example |
| --- | --- |
| `fn` expression | `xs->map(fn(x) => x * 2)` |
| Shorthand: a property or method chain on the item | `users->filter(.active)`, `names->map(->trim()->upper())` |
| Local function | `let short = fn(s: string) => s->trim()` then `xs->map(short)` |
| Declared function | `fn double(x: int): int => x * 2` then `xs->map(double)` or `let twice = double` |

A function is a value wherever an expression is allowed. Store it in a list or map, bind it with `var`, return it, pass it to another function or print it. Its type is `function`, or a [typed signature](#typed-function-types) where one is written.

```kscript
fn double(x: int): int => x * 2
fn twice(f: function, x: int): int => f(f(x))
fn adder(n: int): function => fn(x: int) => x + n
let steps = [double, adder(5)]
echo steps[1](1)             // 6
echo twice(adder(1), 3)      // 5
echo {up: fn(s) => s->upper()}.up("hi")
```

| Rule | Behaviour |
| --- | --- |
| Captures | A function value copies the bindings it reads when the value is created. Assigning a captured binding inside the body reports `KS_IMMUTABLE` |
| `let f = fn…` | Still names the function. A call or callback expands it inline and reads the current bindings. Using `f` as a value copies them at that point |
| Calling a value | `f(x)`, `make()(x)`, `table.key(x)` or a list item such as `fs[0]` followed by its arguments. Arguments are positional. A label reports `KS_LABEL`. A value whose type cannot be a function reports `KS_CALL` |
| Checks at run time | The wrong argument count reports `KS_ARGUMENT`. An argument that does not match a declared parameter type, or calling a value that is not a function, reports `KS_TYPE`. The result has type `any`, unless the value has a [typed signature](#typed-function-types) |
| Declared functions | Only functions with required positional parameters are values. Optional, default or grouped parameters report `KS_SIGNATURE`. A private export reports `KS_PRIVATE` |
| Display and equality | `echo` prints `<function>`. JSON output and sorting reject a function with `KS_TYPE`. `==` is true for the same function with equal captures, so `f == f` and `adder(1) == adder(1)` hold |
| Cost | Creating a value checks every captured value and counts that work against the step limit |

A function that is not a value of one parameter reports `KS_ARGUMENT` as a callback. A library that calls a function value needs every host delegation that any function value in the program requires, as for block methods. `kscript/desktop`, and a package with `"handlers": true`, calls the functions of the application [with their own rights](security.md#a-librarys-own-program). The check does not follow which values reach the library, so a generic helper such as `apply(f)` fails to lock with `KS_GRANT` once the application creates any function value that uses a granted library.

`terminal.askAs` of `kscript/terminal` is the one exception. It is reviewed and calls only the function you give it, so whoever calls `askAs` answers for that function: your application may use any library in it, another package only what it was given.

### A result that its caller can catch

A `fn` written with a result type checks that type. A caller can catch a result that breaks it, as the type `Type`, and try something else.

```kscript
type Age with [int] { min: 18 }

fn first<T>(answers: list<string>, read: fn(string): T): T? {
    for answer in answers {
        try { return read(answer) } catch Type as wrong => echo "no: {answer}"
    }
    return null
}
echo first(["ten", "12", "21"], fn(answer: string): Age => answer->toInt())
```

This prints `no: ten`, `no: 12` and `21`.

| Case | Result |
| --- | --- |
| Nobody catches it | The program stops with the same code and place as before, such as `KS_REFINEMENT` |
| The function has a `try` of its own around the `return` | It does not catch its own result. The caller does |
| A declared function that is passed on, such as `first(answers, readAge)` | Its result check stays fatal. Write `fn(answer: string): Age => readAge(answer)` and let `readAge` return the base type |
| A `fn` without a written result type, a direct call of `let f = fn…`, a callback of a list method | Fatal, as before |
| A record written in the `return` with a mistake that can be seen | An error while compiling |
| A record written with a call, such as `Guest(name: answer)`, or one with a field that is private, hidden, a function or the bare word of an enum | Its fields are checked one by one, and a wrong one stays fatal |

Tests: [typed_readers.rs](../tests/typed_readers.rs), on the VM and as a program.

### Typed function types

`fn(T, U): R` is the type of a function with those parameters and that result. Write it wherever a type is written. Without `: R` the result is `any`. A real provider and a fake fill the same slot, and a mismatch is found before the program runs.

```kscript
interface Issue { id: int, closed: bool }
interface Payments { charge: fn(int): string }
fn select(issue: Issue, keep: fn(Issue): bool): bool => keep(issue)
fn checkout(payments: Payments): string => payments.charge(25)

let issue = Issue(id: 7, closed: false)
echo select(issue, fn(i) => not i.closed)     // true
let fake = Payments(charge: fn(amount) => "fake {amount}")
echo checkout(fake)                           // fake 25
```

This provider returns the wrong type, so `check` reports `KS_TYPE` at `amount`:

```kscript error
interface Payments { charge: fn(int): string }
echo Payments(charge: fn(amount: int) => amount)
```

| Question | Rule |
| --- | --- |
| Nullable | `fn(int): string?` has a nullable result. An optional field or parameter is written `charge?: fn(int): string`. A nullable function elsewhere stays `function?` |
| Match | The same parameter count and types. A declared result must be `R`, or `R` without its `?`. Any result fits an omitted `R` |
| `fn` written in the slot | Parameters it leaves out or marks `any`, and a result it leaves out, come from the slot. A function held in a `let` keeps its own |
| Calling | Arguments are checked while compiling and the call has type `R`, so null safety applies to it |
| No declared result | `R` is checked when the call returns, as other typed boundaries are |
| From `function` or `any` | Parameters are checked when the value enters the typed slot, the result at each call. Failure is `KS_TYPE` on both backends |
| Sealed types | A signature may name one. A function value must declare a sealed result itself, so no dynamic value can create one |
| Permissions | No change. A type never grants access, and the [`KS_GRANT` rule](#function-values-and-callbacks) is the same |
| Editor | Hover, signature help and `describe` show the signature. Completion works on parameters taken from the slot and on call results |
| Limits | 16 parameters. Not inside `list<…>` or a union. A generic function may name its type parameter ([callback bounds](#lists-and-generic-functions)) |

Calls through `->map`, `->filter`, `->count` and `->sortBy` are not yet checked against a signature while compiling; a value that does not fit fails as `function` values do. [Tests](../tests/function_types.rs) and a [longer example](../examples/function-types.kscript).

### Written parameters

A library marks a parameter that takes only what is written in the program: `export fn query(text: written string)`. It stands before `string` or `list<string>`. The caller gives a text, a constant, texts joined or chosen with `? :` or `match`, or a function with only such results; anything else is `KS_SQL` when the program compiles, and such a function is no value. [`kscript/sql`](database.md#raw-sql-and-transactions) marks its SQL text parameters; a migration put together by hand is not checked. See [security](security.md) for who may build SQL.

## Hidden fields

Mark a field, or a whole type, to keep it out of output:

```kscript
type Token with [string] { hidden: true }
interface User {
    name: string
    password: hidden string
    token: Token
}
let user: User = {name: 'ann', password: 'pw', token: 'tk'}

echo user->toJson()                          // {"name":"ann"}
echo user                                    // {name: ann, password: <hidden>, token: <hidden>}
echo user.password->reveal()                 // pw
echo user->withHidden([.password])->toJson() // {"name":"ann","password":"pw"}
```

Model fields take the same spelling. Marking twice is allowed. No declaration removes a mark.

| Use of a hidden value | Result |
| --- | --- |
| `echo`, logs, debugger | `<hidden>` |
| `toJson`, however the value is typed (`any`, `map`, list, nested) | Map entry left out, list element `null`. A hidden value on its own is `KS_HIDDEN` |
| `==`, `<`, `sortBy`, `in`, `contains`, `indexOf`, `unique`, set methods | `KS_HIDDEN`. `== null` is allowed |
| `+`, interpolation, templates, `join`, `toString`, other methods, `.length`, index | `KS_HIDDEN` |
| Host calls (files, SQL, state, cache, queue, send) | `KS_HIDDEN` until revealed |
| Copy, field read, spread, `set`, `merge`, `push`, closure | Stays hidden |
| `set` or `merge` over a hidden entry | The new value is hidden too |
| A plain value added by `push`, `insert` or a new key | Not hidden until checked as its type, for example by passing it to a typed parameter |
| `->type()` | `"hidden"` |

| Method | Meaning |
| --- | --- |
| `->reveal()` | The value. One level only |
| `->hide()` | Mark any value |
| `->isHidden()` | Whether it is marked |
| `->withHidden()->toJson()` | JSON with every hidden value, for that output only |
| `->withHidden([.password, .token])->toJson()` | Only those fields of a declared interface, or of each item of a `list<T>` of one |

`reveal`, `hide` and `isHidden` accept `T?` without a check. `reveal` and `hide` give `T?` back.

`withHidden` is valid only directly before `toJson()`. `.field` is checked at compile time: an unknown field is `KS_FIELD`, a repeat `KS_DUPLICATE`, an empty list `KS_ARGUMENT` and an untyped receiver `KS_TYPE`. It never changes what `echo` or logs show. It calls the built-in `toJson`, not a type's own.

`kscript describe` lists no hidden field and none of a hidden type's `oneOf` or `not` values. A library's typed `field` hook receives `hidden: true` if its `FieldType` declares `hidden?: bool`. A query compares plain values, so reveal a hidden value before passing it.

Limits. This guards against accidental disclosure, not against the script's author, who can call `reveal`. A conversion to a refined type checks the hidden content, so a deliberate check can answer questions about it. A field is only protected if it is marked: the built-in `toJson` on an `any` writes every unmarked field, including ones a type's own `toJson` would leave out.

## Field rules

A `struct` field of type `int`, `handle` or `string` may carry the rules of a [type](native-types.md) inline: `min`, `max`, `oneOf`, `not`, `pattern`, `trim`, `lower` and `upper`.

```kscript
struct Signup {
    name: string with { min: 2, max: 50, trim }
    age: int with { min: 18 }
    password: hidden string with { min: 15 }
}

let input = '{"name": "A", "age": 3, "password": "short"}'->parseJson()
fn report(error: map) {
    for field in error.errors { echo "{field.path}: {field.code}" }
    return null
}
let signup: Signup? = input catch Type => report(err)
```

This prints `age: KS_REFINEMENT`, `name: KS_REFINEMENT` and `password: KS_REFINEMENT`.

| Rule | Behaviour |
| --- | --- |
| Where it runs | Every place the struct is checked: the constructor, literals, typed bindings, parameters and results, nested fields and lists, `Enum.decode`, typed request bodies and a model that composes the struct |
| Constants | A literal or default that breaks a rule fails `check` at the value (`KS_REFINEMENT`) |
| Type of the field | An `int`, `handle` or `string` with rules, like a named type. A `var` that takes its type from the field keeps them. In a model column, `refinement` is `Struct.field` |
| Failures | A caught `Type` failure lists every failing field in [`errors`](#catchable-typed-boundary). An uncaught one stops at the first |
| Composition | `with [A]` keeps the rules of `A`'s fields. Declaring the field again, with or without rules, is `KS_DUPLICATE` |
| Not allowed | Rules on an `interface`, on a named, list, union or other native type (`KS_TYPE`), an empty block, or `hidden: true` inside it (write `hidden` before the type) |
| `describe` | Lists `min`, `max`, `oneOf` and `not` under `rules`. A hidden field is not listed |

A rule is checked when a value enters the struct type; it is not access control. For that, mark the field [private](#private-fields).

### Your own message for a rule

Write `else "..."` after `min`, `max`, `oneOf`, `not`, `pattern`, [`tidy` or `check`](#your-own-tidying-and-check), or a [cross-field rule](#cross-field-rules). The entry in [`errors`](#catchable-typed-boundary) then carries it.

```kscript
type Code with [string] {
    min: 3 else "Use 3 letters or more"
    pattern: /[a-z]+/ else "Use small letters only"
}
struct Voucher {
    code: Code
    uses: int with { min: 1 }
    starts: int
    ends: int
    rule starts < ends else "The end comes after the start"
}

let input = '{"code": "AB", "uses": 0, "starts": 2, "ends": 1}'->parseJson()
fn report(error: map) {
    for field in error.errors {
        echo "{field.path}|{field->get("rule") ?? ""}|{field->get("message") ?? ""}"
    }
    return null
}
let voucher: Voucher? = input catch Type => report(err)
```

This prints `code|min|Use 3 letters or more`, `uses|min|` and `||The end comes after the start`.

| Part | Behaviour |
| --- | --- |
| `rule` | The broken rule of a type or a field: `min`, `max`, `pattern`, `oneOf` or `not`. When a value breaks more than one, the first in that order. A rule between fields has no name: its entry has [`fields`](#cross-field-rules) |
| `message` | Present only when the rule has one. Also shown by `check` for a literal that breaks the rule, and by the terminal for a failure that nothing catches |
| Text | Quoted text without `{}`, of 1 to 256 characters. It is plain text: print or render it as text, not as HTML |
| Not on | `trim`, `lower`, `upper`, `hidden`, sealed types and `rule match` |
| `describe` | `messages` beside the rules, and `message` on a `crossFieldRules` entry |

### Your own tidying and check

`tidy: name` and `check: name` name a function of yours, or of a library. `tidy:` gives the value to keep. `check:` gives a `bool`. A value goes through `trim` and `lower`, then `tidy:`, then `min`, `max`, `pattern`, `oneOf` and `not`, then `check:`.

```kscript
fn digits(text: string): string => text->replace(" ", "")->replace("-", "")

fn isLuhn(number: string): bool {
    var sum = 0
    for i in 0..number.length {
        let at = number.length - 1 - i
        var n = number->slice(at, at + 1)->toInt() ?? 0
        if i % 2 == 1 {
            n = n * 2
        }
        sum = sum + (n > 9 ? n - 9 : n)
    }
    return sum % 10 == 0
}

type Card with [string] {
    tidy: digits
    pattern: /[0-9]{12,19}/
    check: isLuhn else "That card number is not right"
}

let card: Card = '"4242 4242 4242 4242"'->parseJson()
echo card->mask("*", 4)
```

This prints `************4242`.

| Part | Behaviour |
| --- | --- |
| Runs | When a value is made: input, a struct field, an argument, `let`. A written literal too, when the program runs, not while it builds. It can run again when the value crosses a typed boundary again, so tidying twice must give the same text |
| Tidied value | It is the value: stored, shown and seen by the other rules. A `tidy:` may take the base type and give the base type |
| Refused | `check:` gives `false` or throws: `rule` is `check`. `tidy:` throws: `rule` is `tidy`. Each takes `else "..."`. What was thrown is not shown |
| Runtime error | An overflow, a bad index or another error of the function keeps its own code, such as `KS_OVERFLOW`, and names no rule |
| No host | No file, network, database, setting, time or random numbers, and no `echo`. The build refuses it (`KS_CHECK`), in the function and everything it can reach, also a function value it only makes |
| No nesting | It cannot use a type that has a `tidy:` or `check:` |
| Step limit | 1,000,000 steps for each call, also counted against the run. Over it, the run ends with `KS_STEP_LIMIT`, which `catch` cannot handle |
| Not on | An exported `const`, a settings field, a sealed type |
| Building | A type with a `tidy:` checks a written literal for its base type only, since the rules look at the tidied value |

## Cross-field rules

A rule that needs two fields is a `rule` line on the `struct`, or in the block of a model: `orm Stay { id: orm.Id, starts: int, ends: int; rule starts < ends }`. Another block refuses it (`KS_SYNTAX`). In a block it does not start with a bracket.

```kscript
struct Unit {
    health: string
    sitePort: int with { min: 0 }
    rule health == "" or sitePort > 0
}

let input = '{"health": "/up", "sitePort": 0}'->parseJson()
fn report(error: map) {
    for field in error.errors { echo "{field.expected}: {field.code} {field.fields->join(", ")}" }
    return null
}
let unit: Unit? = input catch Type => report(err)
```

This prints `Unit: KS_REFINEMENT health, sitePort`.

| Rule | Behaviour |
| --- | --- |
| Expression | The struct's own fields (composed ones too), `int`, `float`, `string`, `bool` and `null` literals, `== != < <= > >=`, `in [..]` and `not in [..]` with a field on the left and literals in the list, `and`, `or`, `not` and parentheses. A call is `KS_SYNTAX` |
| Fields | `int`, `float`, `string`, `handle`, `bool` and string enums, optional or `hidden`. Others are `KS_TYPE`. A `private` field is `KS_PRIVATE`: the result would tell another file about it |
| Where it runs | Wherever the struct is checked, constructors, literals and a record [given to a model library](#query-fields) included |
| Order | After the field rules of the fields it reads. A rule reading a failed field is skipped, the others still run |
| `null` | `== null` and `!= null` work. Ordering a `null` is unknown, and an unknown rule fails |
| Failure | `KS_REFINEMENT`. In `errors`, one entry per failing rule: `path` is the struct's (empty at the top), `expected` its name and `fields` the fields the rule reads, once each, in the order first read. A `json` mapping renames `fields` as it does `path`. No value is reported |
| Message | [`rule a < b else "..."`](#your-own-message-for-a-rule). A library that changes some columns of a stored record does not get it yet |
| Constants | A literal that breaks a rule fails when it runs, not at `check` |
| Impossible tests | `==`, `!=`, `in` or `not in` with a literal the field never holds is refused at that literal: `KS_REFINEMENT` (`"Root"` on a `lower` field, a value outside its `min` or `pattern`, a handle without `@`), `KS_ENUM` for an unknown enum member, `KS_TYPE` for a decimal on an `int` |
| Composition | `with [A]` keeps `A`'s rules |
| Not allowed | `interface` or generic structs, more than 32 rules on a struct |

`describe` lists them as `crossFieldRules: [{fields, rule}]`, `rule` being the source text, composed structs first and then in declaration order. A rule that reads a `hidden` field is left out, and the key is absent when none is listed. Completion after `rule ` offers the fields and `match`.

### Required fields by case

When the fields a struct needs depend on other fields, write a `rule match`. Each line says which fields that case requires.

```kscript
enum Method { card, sepa, cash }
struct Payment {
    method: Method
    country: string
    zip?: string
    vatNumber?: string
    rule match (method, country) {
        where method == "card" and country in ["US", "CA"] => [zip]
        where method == "card" => []
        where method == "sepa" => refuse
        any => [vatNumber]
    }
}
echo Payment(method: "card", country: "US", zip: "90210").zip
```

| Part | Meaning |
| --- | --- |
| `(method, country)` | The only fields a line may test, one to eight: `int`, `string`, `handle`, `bool` and string enums, optional or `hidden` |
| `where` | Tests joined by `and`: `==`, `!=`, `in [..]`, `not in [..]`, each a listed field on the left and literals on the right. `or`, `not`, `<` and calls are `KS_SYNTAX`, an unlisted field is `KS_FIELD`, a word the enum lacks is `KS_ENUM` |
| `any` | Every case left |
| `=> [zip]` | These fields must not be null. Each must be optional or nullable (`KS_TYPE` otherwise). `[]` requires nothing. At most 64 |
| `=> refuse` | The combination is not allowed |

| Check | Result |
| --- | --- |
| Order | The first line that applies decides. At most 32 lines |
| A line earlier lines fully cover, or that contradicts itself | `KS_UNREACHABLE` at the line |
| A forgotten combination | `KS_MATCH` at the closing `}`. `missing` holds one uncovered case, such as `method == "sepa" and country not in ["US"]`, and `arms` the line to add. The quick fix adds it as `refuse` |
| What counts as covered | Enums and `bool` value by value, and null for an optional field. `string` and `int` need `any` (or a `not in` for the rest) |
| A rule too large to check | `KS_LIMIT` |
| A missing required field | `KS_REFINEMENT` whose `fields` names only the missing ones |
| `refuse` | `KS_REFINEMENT` whose `fields` names the tested ones |
| A tested field that failed its own check | The rule is skipped |

`describe` gives `{fields, match, lines}` for it, each line with `where` or `any: true` and `requires` or `refuse: true`. It is left out when a line tests a `hidden` field. Completion knows each place in the block. There are no `rule X when Y` lines and no positional arms. Tests: `tests/rule_match.rs`.

### Ask a model about a field

**Experiment, `host` builds run it.** Some answers are only in the database: an email is free, a team exists. An `ask` line of the `struct` says which. Only the body of a [typed handler](#handlers-by-kind) asks, and the answer is in the same report as every other problem of the form.

The [HTTP chapter](http.md#ask-the-database-about-a-form) has a whole example. The lines stand in the `struct`, after its fields:

| Part | Meaning |
| --- | --- |
| `ask email free in User.email` | No record has the value |
| `ask team exists in Team` | A record has it as its key. `in Team.slug` names another field |
| The field | One scalar, or for `exists` a `list` of scalars: every item must be there, up to 100 |
| The word | Belongs to the library that declares the model. `kscript/orm` has `free` and `exists` |
| The model | One that a library declares, from this file or an import |

| Rule | Behaviour |
| --- | --- |
| When | After the whole body was read and checked. Each line asks in turn, with the checked value |
| Before that | Guards, the policy of the handler and every [typed segment](#typed-route-literals) of the path |
| Skipped | A field that was not sent, is null or an empty list, or that another problem names, in `path` or `fields`. The other lines still ask |
| "No" | An entry `{code: "free", path: "email", expected: "email"}` in `errors`. The handler does not run |
| A hidden value from the block library | No model may see it, so the field has the entry `KS_HIDDEN`. Without an `ask` line a `string` field takes it |
| `with [Signup]` and `email from Signup` | The first brings the `ask` lines. The second copies the type of the field only, as for a [`rule`](#cross-field-rules) |
| Other checks of the struct | A constructor, a literal, a typed binding, `fromForm`, a parameter: only the rules, and never a query |
| Editing | When the handler takes a record of that model, from the path or a [provider](#handlers-by-kind), `free` leaves this record out. Nothing in the body can name it |
| `->asks(budget)`, or `asks: budget` on a group | ⚠️ Required. A declared function that returns `bool` and takes what a guard takes. It is called at most once for a request, just before the first question. The nearest one counts |
| The budget says no | Nothing is asked. Known problems are answered as usual, and otherwise `errors` holds one entry with the code `limit` and an empty `path` |
| The question fails | The route's `fail` hook, so 500. Never a passed check |
| The policy of the handler | Asked before the first question, and once more when the handler is called |

| Mistake | Code |
| --- | --- |
| Unknown model, field or word | `KS_NAME`, `KS_FIELD`, `KS_CALL` |
| Not a model of a library, a field of another type, `free` on a list | `KS_TYPE` |
| A `hidden` or `private` field on either side | `KS_HIDDEN`, `KS_PRIVATE` |
| The same word twice for a field, or more than 8 lines with the composed ones | `KS_DUPLICATE`, `KS_LIMIT` |
| On an `interface`, a generic struct or in `with { }` | `KS_SYNTAX` |
| A route without a budget, or a budget that is not a function | `KS_MISSING`, `KS_ARGUMENT` |
| Two records of the model, a record from the query or from a segment that only the budget reads, or `->asks` where nothing asks | `KS_ROUTE_PARAM` |
| An `ask` line in a struct inside the body, or in one struct of a union body | `KS_TYPE`: nobody would run it |

⚠️ Keep the `unique` index. Two requests can both find a value free. The index decides, and `create` answers 422 at the same field.

`describe` lists `asks: [{field, ask, in, column}]`, with `column` null for the key. Completion offers the fields, the words, the models and their fields. The hooks are in the [block table](#typed-blocks-from-libraries). Tests: `tests/asks.rs`.

## Private fields

A `struct` field is `private set` (others read it) or `private` (others neither read nor write it). Write it before the type.

```kscript
struct Account {
    owner: string
    balance: private set int = 0
    secret?: private string
    fn deposit(amount: int): Account => Account(owner: this.owner, balance: this.balance + amount, secret: this.secret->reveal())
}

let account = Account(owner: "ann")->deposit(5)
echo account.balance
```

This prints `5`.

| Rule | Behaviour |
| --- | --- |
| Who sets it | A constructor call or literal written in the declaring file. Parsed data and maps never do, even there |
| Other files | Naming it is `KS_PRIVATE`, except reading a `private set` field. A constructor uses the default or leaves an optional field absent; a required one with no default cannot be constructed there |
| Data | A supplied private key is `KS_PRIVATE`. A missing required field is `KS_FIELD`, so only optional private fields let data become the struct |
| Copies | `set`, `merge` and spread give a map. It passes the struct's check again only without private keys |
| `private` | Covered like `hidden` and left out of JSON, `withHidden()` included. In the declaring file `this.secret` is a `hidden` value, so `->reveal()` works there only |
| Constructor value | A struct with private fields has no constructor value (`let make = Account` is `KS_PRIVATE`) |
| Other types | A `private` value can sit in an `any` field. Any other rule applied to it is `KS_PRIVATE` without looking at it |
| Generics | A `private` field cannot have a type parameter type (`KS_TYPE`). `private set T` can |
| Storage | JSON drops `private` values, so stored or queued data cannot be decoded back with them |
| Composition | `with [A]` keeps `A`'s marks; only `A`'s file names those fields. Any other file's struct that declares one again is `KS_PRIVATE`, on the composing struct or on another it composes. A composed struct is not accepted where `A` is expected if `A` has private fields. A checked `A` can become a composed struct, in a typed binding, a parameter or a field, when `A`'s private fields are all `private set`: the value was made by `A`'s file, and the new rules are checked. That is how `struct Photo with [http.Upload] { rule size <= 5000000 }` takes an upload |
| Equality | A checked struct with private fields does not equal a plain map with the same entries |
| `describe` | Omits `private` fields, constructor parameters included, and lists `private set` under `access` |

`private hidden` is `KS_SYNTAX`: `private` already covers the value. A literal inside a list or a `match`, ternary or `??` branch is not yet treated as the declaring file's own, and fails with `KS_PRIVATE` when it runs; call the constructor there.

## Derived fields and nested structs

`field from Type` takes a field from another struct, so a change to the source applies to both. A struct written inside a struct adds fields to it.

```kscript
struct User {
    id: int
    name: string with { min: 2 }
    token?: hidden string
}
struct PublicUser {
    id from User
    displayName from User.name = "Guest"
}
struct WaitList {
    email: email
    struct Api { source: string }
}
struct UsaMember {
    country: "US"
    zip: string
}

let view = PublicUser(id: 1, displayName: "Ann")
let entry = WaitList.Api(email: "ann@example.com", source: "web")
let parent: WaitList = entry
echo view
echo parent.email
echo UsaMember(zip: "94016").country
```

| Rule | Behaviour |
| --- | --- |
| `id from User` | The source field has the same name. `name from User.other` picks another. `alias.User` works for imports |
| What is derived | The type, [field rules](#field-rules), `hidden`, `private set` and `private`. It takes no `with` of its own |
| Default | Never copied. `name from User = "Ann"` writes one, checked against the source's rules |
| `?` | Your choice, whatever the source has: `name? from User` is optional, `name from User` is required |
| `private set` source | Any file may derive it. The field stays `private set`: only the deriving file sets it, on its own struct, and data never does. The result is not accepted as the source struct |
| `private` source | Only in the file that marked it, else `KS_PRIVATE` |
| Bad source | Not a visible struct is `KS_TYPE`, an unknown field `KS_FIELD`, fields deriving from each other `KS_LIMIT` |
| Nested struct | `WaitList.Api` has every field of `WaitList`, its methods, rules and marks, like [`with [WaitList]`](#field-rules). It is exported with its parent |
| Adds only | Declaring a parent's field again is `KS_DUPLICATE`. Fields only: no methods, `with`, type parameters or deeper nesting (`KS_SYNTAX`) |
| Literal field | `country: "US"` is a `string` that is always `"US"`. The constructor fills it in; data and map literals must have it. Another value is `KS_REFINEMENT`. Plain text in a `struct` only, without `?`, `hidden`, `private`, `with` or `=` (`KS_SYNTAX`) |

The editor offers `Api` after `WaitList.` in a type and as a constructor, and follows it in go-to-definition, references and rename, also through an import. As for any struct, a name inside `with [..]`, `list<..>`, `fn(..)` or after `json Name for` is not followed yet, and a rename that would miss one is refused.

### Write a value as another struct

`value->toJson(Struct, {field: value})` writes a value as a struct derived from it. Fields derived from the value's type are read from it. The second argument gives the others.

```kscript
struct User {
    id: int
    name: string
    token?: hidden string
}
struct PublicUser {
    id from User
    displayName from User.name
    age: int with { min: 18 }
}

let user = User(id: 1, name: "Ann", token: "t")
echo user->toJson(PublicUser, {age: 30})
```

This prints `{"age":30,"displayName":"Ann","id":1}`.

| Rule | Behaviour |
| --- | --- |
| Read from the value | A field written `from` the value's struct or one it composes. A field with the same name but no `from` is not |
| Second argument | A map literal, left out when nothing is needed. It may also replace a derived field. An unknown field is `KS_FIELD`, anything but a literal `KS_ARGUMENT` |
| Left over | Its default or [literal](#derived-fields-and-nested-structs), else it is absent when optional and `KS_FIELD` when required |
| May be null | A source that may be null and a target that may not is `KS_NULLABLE`: give the field in the second argument |
| Checks | Every rule of the target, field and [cross-field](#cross-field-rules). A failure stops the program, like the struct's own literal |
| `hidden`, `private` | Never written. `private set` is written from the value, and only its own file may give another |
| Refused, `KS_TYPE` | A list, a union, a map or an untyped value (use a typed `let` first), and a struct with its own `toJson` on either side. An own `toJson` that takes arguments is called instead |

Check: `cargo test --locked --all-features --test it -- derived_types:: lsp::`.

## Unions of structs

`type AnyMember = UsaMember | GbMember` is a value that is one of several structs. `match` on the struct names says which, and the variable then has that struct's type.

```kscript
struct Member { id: int }
struct UsaMember with [Member] { country: "US", zip: string }
struct GbMember with [Member] { country: "GB", postcode: string }
type AnyMember = UsaMember | GbMember

fn area(m: AnyMember): string => match m {
    UsaMember => m.zip
    GbMember => m.postcode
}
fn read(text: string): string {
    let m: AnyMember = text->parseJson()
    return "{m.id} {area(m)}"
}
echo area(UsaMember(id: 1, zip: "94016"))
echo read('{"country": "GB", "id": 2, "postcode": "N1"}')
```

| Rule | Behaviour |
| --- | --- |
| Members | 2 to 32 visible structs, separated by the vertical bar. No generics, enums, errors, contracts, block models or other unions (`KS_TYPE`), no `?` or `list<..>` (`KS_SYNTAX`), no repeats (`KS_DUPLICATE`) |
| Before a `match` | Only fields every member has with the same type are readable, else `KS_FIELD`. A literal such as `country`, two inline rules, and a field `private` in any member are not the same type |
| `m["zip"]` | `KS_TYPE`. Use a dot on a shared field, or match |
| `match m` | Arms are struct names. Every member is named or the match ends with `any`, else [`KS_MATCH`](#a-match-covers-every-variant). A repeated arm is `KS_UNREACHABLE` |
| Narrowing | The matched variable, inside a struct's arm. `match order.member` selects but narrows nothing: use a `let` first |
| What enters | A member struct, a union of some of the members, or untyped data. Another struct is `KS_TYPE`, even with the same fields |
| Untyped data | `parseJson`, request bodies, map literals and `any` need one field that is a different literal in every member. Without one, `KS_TYPE` where the data becomes the union. A callback (`list->map(f)`), a generic result and an untyped function are checked when they run instead, with the same `KS_TYPE` |
| `==`, `toJson`, printing | As the struct itself. `toJson` is `KS_METHOD` when a member has its own `toJson`: match first |

A union that is never read from data needs no literal field:

```kscript
struct Cat { name: string, lives: int }
struct Dog { name: string }
type Pet = Cat | Dog
fn say(p: Pet): string => match p {
    Cat => "{p.name} has {p.lives} lives"
    any => "{p.name} is a dog"
}
let pets: list<Pet> = [Cat(name: "Tom", lives: 9), Dog(name: "Rex")]
for pet in pets { echo say(pet) }
```

⚠️ A value forgets its struct once it is untyped: `list[0]`, a ternary, a `match` result, a map literal or an untyped list. Give it the union type first (`for pet in pets`, a typed `let`, parameter or result keeps it), or add a literal field.

⚠️ A `match` arm naming a struct needs a union. On any other subject it is `KS_TYPE`; it used to compile and never run.

Not built: narrowing with `if` and unions of models. A model's field can hold [the ID of one of several models](#the-id-of-one-of-several-models). Check: `cargo test --locked --all-features --test it struct_unions::`.

## JSON mappings

`json Name for Type` gives a struct's fields other keys on the wire, or a place inside nested data. It changes keys only; the rules stay on the struct.

```kscript
struct Member {
    email: email
    name: string with { min: 2 }
}
json MemberApi for Member {
    email: "email_address"
    name: "full_name"
}

let body = '{"email_address": "ann@example.com", "full_name": "Ann", "admin": true}'
let member: Member = body->parseJson(MemberApi)
echo member->toJson(MemberApi)
```

This prints `{"email_address":"ann@example.com","full_name":"Ann"}`.

Unknown keys are dropped unless the mapping says otherwise. `strict` rejects them, and a `...field` line keeps them.

```kscript
struct Plan {
    name: string
    extra?: map
}
json PlanApi for Plan {
    name: "plan_name"
    ...extra
}
json StrictPlan for Plan strict {
    name: "plan_name"
}

let plan: Plan = '{"plan_name": "pro", "seats": 3}'->parseJson(PlanApi)
echo plan->toJson(PlanApi)
```

This prints `{"plan_name":"pro","seats":3}`. Read through `StrictPlan`, the same body fails on `seats`.

### Reach into nested data

A key may be a path. A nested struct takes the mapping of its own type, and so does a list of them.

```kscript
struct Owner {
    login: string
    admin: bool
}
json OwnerApi for Owner {
    admin: "site_admin"
}

struct Repo {
    name: string
    stars: int
    owner: Owner
    license?: string
}
json RepoApi for Repo {
    stars: "counts.stars"
    owner: "made_by" with OwnerApi
    license: "license.spdx_id"
}

let text = '[{"name": "kscript", "counts": {"stars": 12}, "made_by": {"login": "kyle", "site_admin": true}}]'
let repos: list<Repo> = text->parseJson([RepoApi])
echo repos->toJson([RepoApi])
```

This prints `[{"counts":{"stars":12},"made_by":{"login":"kyle","site_admin":true},"name":"kscript"}]`.

| You write | It means |
| --- | --- |
| `"owner.login"` | The key `login` in the object under `owner` |
| `"items[0].name"` | A position in a list. ⚠️ Such a mapping only reads: `toJson` with it is `KS_TYPE` |
| `["app.version"]`, `["items", 0, "name"]` | Exact steps, for a key that holds a dot or a bracket |
| `owner: OwnerApi` | The nested struct, or a list of it, under the field's own name |
| `owner: "made_by" with OwnerApi` | The same under another key or path |
| `text->parseJson([RepoApi])`, `repos->toJson([RepoApi])` | A list of the struct. The brackets say so: without them a list is `KS_TYPE` |

| Input | Result |
| --- | --- |
| A step is missing or `null` | The field was not sent: `null` for an optional one, `KS_FIELD` with the whole path otherwise |
| A step holds another kind of value | `KS_TYPE` at that step, `expected` `map` or `list`, also for an optional field |
| Writing | Fields with one parent share its object. A parent of absent fields is left out, and `null` stays `null` |

A path has at most 16 steps and 256 bytes. An empty step, a first step that is a position or a control character is `KS_SYNTAX`. A path that is another field's path, or goes through it, is `KS_DUPLICATE`. ⚠️ A key with a dot used to be one key: write it in brackets now.

### Rules

| Rule | Behaviour |
| --- | --- |
| Keys | A field the mapping leaves out keeps its own name. Two fields under one key are `KS_DUPLICATE`, as is a key that is a `private set` field's name. An unknown field is `KS_FIELD` |
| `parseJson(Name)` | Reads the mapped keys, then checks the struct, nested tagged enums decoded. Every other key is dropped, a mapped field's own name included |
| `strict` | Written before `{`. Every unknown key, also in an object that a path goes through (`owner.id`), is a `KS_FIELD` failure in [`errors`](#catchable-typed-boundary), with the field failures. `path` is the key, cut at 128 characters, `expected` is empty, and `errors` holds at most 64 entries. A mapped field's own name is unknown |
| `...field` | Unknown keys and their values, unchecked, are kept in `field`, those beside a path under their parents (`{"owner":{"id":1}}`): a `map` field that is not `hidden`, `private` or `private set` and has no key. It is empty when there are none. A declared field's name or key is never kept |
| `...field` on `toJson(Name)` | Writes the kept keys beside the declared ones. An entry under a declared field's name or key is left out, however it got into the map |
| Both | `strict` with `...field` is `KS_TYPE`, and so is `strict` with a position in a path. What a list holds beside a position is not kept. A nested mapping has its own `strict` and `...field` |
| Failures | A `Type` failure lists every failing field in [`errors`](#catchable-typed-boundary), with `path` under the sender's keys, such as `[1].made_by.site_admin`. No input value is carried |
| `toJson(Name)` | Writes the declared fields under their keys. `hidden` and `private` fields are never written |
| `private set` | Written under its key. Input that supplies it, under its key or its name, is `KS_PRIVATE` |
| `private` | Naming it in a mapping is `KS_PRIVATE`, in every file |
| Editor | Completion offers mapping names in `parseJson(`, `toJson(` and `->reads(`, those that fit after a field, struct names after `for` and unmapped fields inside the braces. Definition and rename follow every one of them |
| Scope | A nested struct without a mapping keeps its own names. A field that names a mapping holds that struct, a list of it or an optional one. A mapping may name itself |
| Sharing | `export json`, or `export { Name }`, then import it like a type |
| A request body | `post("/repos", store)->reads(RepoApi)`, or `->reads([RepoApi])` for a list. See [a mapped body](#a-mapped-body) |
| Not a type | A mapping is only an argument of these methods. A struct with its own `toJson` refuses `toJson(Name)` |

`kscript make type Repo --sample data/repo.json` [writes the struct and the mapping](scaffolding.md#make-a-type-from-json) from an answer that you have.

`json` stays an ordinary name anywhere else. Not built: a mapping of a union, and renaming a tagged enum's `#tag`. To accept more keys, declare them, with [`with`](#field-rules) to compose another struct.

## Read a form

A form sends only text. `T.fromForm(fields)` reads each field as the type `T` declares for it, so nothing is named twice.

```kscript
type Title with [string] { min: 1, max: 40 }
struct NewNote {
    title: Title
    tags: list<string>
    ids: list<int>
    pinned: bool
    remind?: int
    code: hidden string
}

fn read(fields: map): string {
    let note: NewNote = NewNote.fromForm(fields) catch Type => return err.errors->map(fn(e) => "{e.path}: {e.expected}")->join(", ")
    return note->toJson()
}
echo read({title: "Tea", tags: "hot", ids: ["7", "8"], pinned: "on", remind: "", code: "4711"})
echo read({title: "", ids: ["7", "x"], code: "4711"})
```

It prints `{"title":"Tea","tags":["hot"],"ids":[7,8],"pinned":true}` and `ids[1]: int, title: Title`.

`fields` is what the form library decoded: a name sent once is one text, a name sent more than once is a list of texts. [`kscript/web`](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-web/README.md#show-a-form-again) gives it as `form.values`.

| Declared | Reads |
| --- | --- |
| `int`, a refinement of it | Whole decimals such as `12` or `-3`, in 64 bits. Not `012`, `+3`, `-0`, `3.0`, `3e0` or a space |
| `float` | `12`, `-1.50`, `0.5`: at most 15 digits on each side of the point. No exponent and no zero in front |
| `bool` | `on`, `true` and `1`, or `off`, `false` and `0`. Not sent is `false`, and null for `bool?` |
| Text, an enum or another text type | The text, checked by the type |
| `list<T>` | One text is a list of one. Each item is read as `T`. Not sent is `[]`, and null for an optional list |
| Any optional field, blank | Not sent. A list is optional as a whole, so a blank item is still an item |
| A required field, blank | The type decides, so `string` accepts it. A refusal is `KS_FIELD` |
| One value, sent twice | `KS_TYPE` |
| Anything that is not text | Left as it is and checked by the type |

| Rule | Detail |
| --- | --- |
| Where | A struct, or a union of structs that a literal field tells apart. A generic struct, an error and a model have none. A component reads its inputs with `apply` |
| Names | Only top-level fields. A name the type does not declare is dropped, `address.city` included. A `private` field that is sent is `KS_PRIVATE` |
| Failure | A `Type` failure as at a [catchable typed boundary](#catchable-typed-boundary), with every field in `errors`. Without a `catch` the program ends with the first code |
| `err.showable` | The fields a page may show again: every declared one but `hidden`, `private` and nested ones. It holds names, never a value |
| The argument | A map. A hidden value is `KS_HIDDEN`, anything else `KS_TYPE`. ⚠️ Its texts are not marked hidden before the type is checked, so do not print or log it |
| The same rules | A [typed handler](#handlers-by-kind) whose body is a form, and the inputs of a [component action](#component-actions) |

⚠️ Only a form is read this way. In JSON, a query value and an ordinary typed binding `"12"` stays text, so an `int` refuses it.

Check: `cargo test --locked --features host --test it typed_forms::`.

## Exports

A declaration is private to its file unless it is exported, either at the declaration (`export fn`, `export type`, `export view`) or by name in a list.

```kscript
enum Currency { gbp, eur }
struct Price { amount: int, currency: Currency }

fn total(prices: list<Price>): int => prices->map(.amount)->sum()
fn cheapest(prices: list<Price>): Price? => prices->sortBy(.amount)->first()

export { total, Price, Currency }
export {
    cheapest,
}
```

| Rule | Behaviour |
| --- | --- |
| What can be listed | `fn`, `type`, `interface`, `enum`, `const` and named blocks such as `view` and `policy`, declared in the same file. A list may come before or after them |
| Shape | One or more names in braces. It may wrap lines and end with a trailing comma, like `import "x" { a, b }` |
| Unknown name | `KS_NAME` at the name. An imported name cannot be listed again |
| Listed twice, or already exported at its declaration | `KS_DUPLICATE` at the name |
| A `let`, `var` or nested function | `KS_SYNTAX` |
| Constants | `export const` and a list both work. A constant is public as before |
| Editor | A listed name is a reference: definition, references, rename and completion inside the braces use it |

## Imports

`import "x" as y` reaches a module's exports as `y.name`. `import "x" { a, b }` brings only the listed exports into scope as `a` and `b`. `import "x" as y { a }` does both. A module is imported by one statement.

```kscript fragment
import "./prices.kscript" { total, Price, Currency }
import "./cart.kscript" as cart {
    Item,
}
```

| Rule | Behaviour |
| --- | --- |
| What can be listed | Exported functions, types, records, interfaces, enums, constants and block-declared models |
| Unknown or private name | `KS_IMPORT` or `KS_PRIVATE` at the name |
| Listed twice, or equal to an import alias | `KS_DUPLICATE_IMPORT` at the name |
| A local declaration, binding, parameter or block field with a listed name | `KS_DUPLICATE`. A listed name is never shadowed |
| Unlisted exports | Not in scope, including as `->name` methods. A type's own methods follow the type |
| Forms keyed on an alias | `alias { }` blocks, docblock fences, builders, views, member hooks and command providers need `as`. Listing `block` or `docblock` imports an ordinary function |
| Fence bodies | A listed name is not visible inside a view or html fence. Use an alias there |
| Grants and locks | The same as an alias import. Listed names are not recorded in the lock |

### Libraries offered by a library

One import can bring several libraries. After `import "kscript/website" as web`, `web.html` and `web.routes` are the libraries themselves. `kscript/website` comes with the release after 0.16.0.

````text
import "kscript/website" as web

view Home(name: string) {
    ```html
    <h1>Hello, {name}!</h1>
    ```
}

fn home(request: web.http.Request): web.view.Html => Home("world")

routes { get("/", home)->name(home) }
````

| Rule | Behaviour |
| --- | --- |
| Offer a library | `export import "owner/name" as member` in the entry file of a library that declares it as shared. Elsewhere `KS_REEXPORT` |
| Use it | `web.member.name` for functions, types, constants and methods |
| Blocks | `view`, `component`, `routes` and other block words are written bare. Two libraries with the same word: `KS_MEMBER_AMBIGUOUS` |
| The alias | Reserved in the file. `web` and `web.html` alone are no values |
| Cost | A member no code names is not loaded and needs no grant |

See [the decision](packages.md#decision-one-import-for-several-libraries) for locks, permissions and nested bundles.

## Naming and bindings

| Existing idiom | Proposed spelling |
| --- | --- |
| `$user.first_name` | `user.firstName` |
| `@get_user($id)` | `getUser(id)` |
| `$value->to_string()` | `value->toString()` |
| `file_path`, `one_of` | `filePath`, `oneOf` for the type refinement rule |
| `@Joan` as a handle | `@Joan` |

Use lower camelCase for bindings, constants, labels, enum values, methods and functions. Use PascalCase for declared types, enums and components. Preserve external spellings for JSON, environment keys, database columns and public protocols. Keep `.kscript` readable. Evaluate `.ks` as an additional extension after checking editor and OS conflicts.

| Name | Rule | Diagnostic |
| --- | --- | --- |
| `type`, `class`, `enum` or `interface` name | Starts with a capital letter, since [`catch`](#exceptions) reads a capitalised word as a type | `KS_NAMING` error |
| Type name with `_`, and the same for a `view`, model or policy name | PascalCase | `KS_NAMING` warning |
| `let`, `var`, `const`, `for` and `catch` bindings, functions, methods, parameters and enum members | Lower camelCase. `_` alone is allowed | `KS_NAMING` warning |
| Import aliases, map keys, record and interface fields, named arguments, library block hooks, and enum members written entirely in capitals and digits, such as `GET` or `HTTP2` | External spellings keep their form | None |

`kscript check` returns warnings in `diagnostics` with `"severity":"warning"` and exits with 0. A warning never stops `run` or `build`. Only the checked file is linted, never its imports. The editor shows warnings with [kscript/lsp](https://github.com/orimovo/kscript-libraries).

A known [currency code](../src/syntax.rs) followed by a digit is a money literal, such as `GBP5`. A binding, function, constant, type or import alias with that spelling fails with `KS_DUPLICATE`. Other words of three capitals and a digit, such as `MAX1`, `UTF8`, `ISO8601` and `SHA1`, are ordinary names.

Propose `let` for immutable bindings, `var` for reassignment and `const` for compile-time values. Infer static types where possible, require explicit nullable `T?`, narrow after checks and support `?.` and `??`. Distinguish nullable values from omitted arguments.

Every build profile accepts assignment to an element or field of a `var`: `xs[i] = v`, `m['k'] = v`, `rows[i].total += 1`. A list index may equal the length, which appends. Only the final map key may be new. Values stay values: another binding holding the same collection does not change. Assigning under a `let` reports `KS_IMMUTABLE`; models and other typed values report `KS_TYPE`. A bad index, key or size is catchable. A local `fn` called in place writes the outer `var`; once it is held as a function value, its captures are immutable and the write reports `KS_IMMUTABLE`.

### Methods on their own line

A method gives back a new value. On its own line, a call that gives back the type it was called on also stores the result: `names->push(x)` means `names = names->push(x)`. This is one rule for lists, maps, text, numbers, your own types and library types.

```kscript
struct Page {
    open: bool
    fn authorize(permitted: bool): Page => Page(open: this.open and permitted)
}

var names = ["ada"]
let before = names
names->push("joan")
var title = " dune "
title->trim()
var page = Page(open: true)
page->authorize(false)
echo names      // [ada, joan]
echo before     // [ada]
echo title      // dune
echo page.open  // false
```

| A call on its own line | Result |
| --- | --- |
| Gives back the receiver's type, on a `var` | Updates it, with the checks of the written assignment: declared types, hidden values, field rules and size limits. A failed update changes nothing |
| The same, on a `let`, parameter, loop variable, captured binding, type name or the result of a call, as in `xs->push(1)->push(2)` | `KS_IMMUTABLE` |
| The same, on an item of a declared list, as in `rows[0]->push(1)` for `list<list<int>>` | Updates it. Each key runs once, then the receiver is read, then the arguments run. This works for built-in methods. Assign the result of your own method |
| The same, in a ternary or in an arm of a `match` whose value is used | `KS_UNUSED_RESULT`. Give the call its own line. In a `match` that is a line of its own, an arm is a line too and updates |
| Gives a list of other items: `map`, `pluck`, `chunk`, `window`, `zip`, `split`, `flatten` | `KS_UNUSED_RESULT` |
| On an untyped value, such as parsed JSON or a field of a map literal | `KS_UNUSED_RESULT`. Assign the result, or declare the type |
| Calls your own method that returns a value and declares no result type | `KS_UNUSED_RESULT` |
| May give back a changed value under another type: `any` from your own method, the nullable type, a refinement of the type, a record with the fields the receiver needs and their types, plain `map` data from a record's method, text as a typed text such as `email` or the reverse, a type, contract or union that one of the two can stand for, or another instance of its generic. This includes `->hide()`, `->round()` on a `float` and `->lower()` on an `email` | `KS_UNUSED_RESULT` |
| Gives any other type, or nothing | Unchanged. The result is dropped |
| Names a method that is both built in and declared by the type | `KS_METHOD_AMBIGUOUS` |
| A plain function that gives back its first argument's type, as in `sorted(xs)` | `KS_UNUSED_RESULT`. A function never changes its argument. Write `xs = sorted(xs)`, or `let _ = check(xs)` to run it for its failures |

Two cases still drop a changed value: a function value that is only an update, such as `fn() => xs->push(1)`, returns the new list and changes nothing, and a plain function is not checked when its result type is `any`, may be null or is not declared, or when it is held in an untyped value. The receiver is read before the arguments run, so `xs->push(xs->pop())` keeps the popped item, as the written assignment does.

Steps inside a block declaration, such as `get("/", home)->name("home")` in `routes { }`, are applied in order as before.

`pop` is the exception that also gives a value: `let last = xs->pop()` stores the list without its last item and gives that item, wherever it is written. It needs a `var` list. An empty list is `KS_INDEX`, which stops the program, so check `xs.length` first. Use `xs->last()` to read without removing, and `xs->take(xs.length - 1)` for the rest of any list.

An unknown method or function names itself and, where there is one, what to write instead: `KS_METHOD` for `xs->append(1)` suggests `->push`, `xs->length()` suggests `.length`, and `KS_CALL` for `int(x)` suggests `x->toInt()`. The JSON diagnostic has `method` or `function`, `suggestion`, and `fix` where an editor can apply it.

`text->split(..)` returns `list<string>`, and an item of a `list<string>` is a `string`, so `parts[0]->length()` fails the check. ⚠️ A `var` that starts as a split result keeps that type: `parts = parts->map(->toInt())` needs a new binding.

### A method that changes `this`

A method of a struct can assign `this`. Call it on a `var` and the changed value goes back into that `var`, beside the method's result. So a stack can give its top item and get shorter.

```kscript
struct Stack {
    items: list<int>
    fn pop(): int {
        let count = this.items.length
        let top = this.items[count - 1]
        this = Stack(items: this.items->take(count - 1))
        return top
    }
}

var stack = Stack(items: [1, 2, 3])
let top = stack->pop()
echo "{top} {stack.items}"
```

This prints `3 [1, 2]`.

| Rule | Detail |
| --- | --- |
| What changes it | `this = ..`, and an update in place of `this`, as in `this->bump()`. A field of a record is never patched, so build the new value, or use `this->set("count", 1)` |
| Where it may be called | Written as a method call on a `var` of the struct, or on `this` in another method that changes it |
| Anywhere else | `KS_IMMUTABLE`: a `let`, parameter, field, item, result of a call, `?->`, an operator such as `a + b`, or a loop over `part()` |
| A value of no written type | `KS_UNTYPED_CALL` when the program runs. Give the variable its type |
| Its result | The result it declares, wherever it is written. A statement that is only the call drops it, and never stores it in the `var` |
| A failure | A method that throws leaves the `var` as it was |
| A generic struct | The new value is checked against the type of the `var` |

The method works on its own copy, so a list that it grows is copied once for each call. Tests: `tests/takes_this.rs`.

### A function of your own as a method

A function whose first parameter is `self` is a method in its own file and in the files that import it. An imported one named like a built-in method for the same type is `KS_METHOD_AMBIGUOUS` at the call.

In its own file it comes last: a method of the type, an import or a built-in with the same name keeps the call. So a function can wrap one, such as `fn upper(self: string) => self->upper() + "!"`, called as `upper(text)`.

```kscript
fn shout(self: string): string => self->upper() + "!"
echo "hi"->shout()
```

### Null safety

`x?->upper()` calls the method only when `x` holds a value, and otherwise gives `null`. What follows in the chain needs `?->` or `??` too. On its own line it [updates a `var`](#methods-on-their-own-line) as `->` does.

A `T?` value may be compared, read with `?.`, defaulted with `??` or passed where `T?` or `any` is expected. Operators, `->` methods, indexing, `for`, conditions and `T` arguments report `KS_NULLABLE` until a check narrows it. A check works on a binding or a field path such as `book.author`.

```kscript
fn find(id: int): string? => id == 1 ? "Dune" : null

fn show(id: int): string {
    let title = find(id)
    if title == null { return "none" }
    return title->upper()
}

echo show(1)
echo (find(2) ?? "unknown")->upper()
```

| Narrowed by | Holds |
| --- | --- |
| `if x != null`, `while x != null`, `assert(x != null)` | Inside the branch or body, after `assert` |
| `if x == null { return }` (or `throw`, `break`, `continue`) | After the `if` |
| `x != null and ...`, `x == null or ...`, `x != null ? ... : ...` | In the right side or branch |
| `x = value` with a non-null value | Until the next assignment |
| `x ?? throw ...` | The result has the type of `x` without `?` |
| `record ?? { ... }` | The literal must have every required field that has no default (`KS_FIELD`) |

Assigning a nullable value ends the narrowing, also inside a loop or a local function. A function stored as a value copies the declared type, so check again inside it. `any` is not checked. Interpolating a null value prints `null`. A recovery binding such as `let n: int = x catch => 0` checks `x` at run time.

## Calls are a language feature

Preserve the [existing binder semantics](https://github.com/orimovo/kscript/blob/master/docs/language.md) for user functions, built-ins, extensions and components. Example signature sketches omit bodies.

```kscript fragment
fn copy(to: filePath, recursive?: bool, overwrite: bool = false)
fn updateUser(add|remove: User)
fn findUser(id: int | email: email | username: handle)
fn schedule(task: Task, (at: int | after: duration)?)
fn send(to: email, (text: string | template: Template), now|later?: bool)
```

| Form | Rule |
| --- | --- |
| `to: filePath` | Required parameter. Support positional arguments before named arguments where the signature permits. |
| `recursive?: bool` | Optional flag. Omission is distinct from an explicit false unless a default applies. |
| `overwrite: bool = false` | Apply the default only when omitted. |
| `add\|remove: User` | Exactly one named choice of the same type. |
| `id: int \| email: email` | Exactly one named choice with different types. Parenthesise alongside other parameters. |
| `at\|after?: duration` or `(at: int \| after: duration)?` | Zero or one named choice. |
| `id: int\|uuid` | One parameter accepting a union of value types. |

A group has no per-member defaults. Preserve the current rule that null or false counts as absent **within a group** and missing members are null in the body. Check dynamic cardinality at runtime. A native type's `oneOf` restricts values and is separate from these parameter groups.

```kscript fragment
folder->copy(to: "/dir", recursive)
folder->copy(to: destination, not recursive, overwrite)
folder->copy(to: destination, recursive: config.recursive)
findUser(username: @Kyle)
schedule(task)
schedule(task, after: 30m)
```

The desired shorthand `folder->copy(to: /dir, recursive)` is refused: `/dir` in a value is the start of a [pattern](#a-slash), and a path can hold spaces and backslashes. Keep quoted paths portable. Today's file API includes `->copy_to(path)`. The folder example proposes a new API, beyond a case rename.

**Boolean flags and local variables.** If an in-scope variable has the same name as the boolean parameter at its positional slot, the call reads the variable. For example, `authorize(permitted)` passes false when the local value is false. After a named argument, in a choice group or at a different position, spell out a colliding name as `recursive: recursive` or `recursive: true`. Ambiguous shorthand produces `KS_ARGUMENT`. Unshadowed flags retain their usual shorthand.

### Members of an enum

`Size.values` lists the members in the order written, so a select box or a check never repeats the names. No member is called `values`. A value of its own for each member is a function with a `match`.

```kscript
enum Size { small, large }
fn price(self: Size): int => match self {
    Size.small => 200
    Size.large => 350
}
for size in Size.values { echo "{size} {size->price()}" }
```

A member may have any name, also a reserved word such as `and`. An enum has at most 4096 members, a record at most 256 fields. A longer one is `KS_SYNTAX` with the `limit`.

### Contextual enum members

Where the compiler expects an enum, a bare word can name one of its members. The development CLI accepts this in typed bindings, parameter defaults, arguments and typed returns. An existing binding wins. Keep the qualified member when the type is unknown or the name is in use.

```kscript
enum Process { site, script }
fn mode(as: Process = site): Process => as
let chosen: Process = script
echo mode(as: script) == chosen
let site = chosen
echo mode(site) == Process.script
echo mode() == Process.site
```

### Operators on a struct

A struct with a method `plus`, `minus` or `times` takes `+`, `-` or `*`, and their `+=` forms on a variable or on an item of a typed list, as in `points[0] += step`. `a + b` is `a->plus(b)`, so the method decides what the right side may be. `==` stays structural. `->sum()` of a list of such structs adds them by `plus` from the first one, and is `null` for an empty list; `plus` then returns the struct.

```kscript
struct Point {
    x: int
    fn plus(other: Point): Point => Point(x: this.x + other.x)
}
echo (Point(x: 1) + Point(x: 2)).x
```

### A struct's schema

`User.schema` is the JSON Schema of the struct, as a map: its `title`, a `type` for each field, limits and listed values of its types, and the `required` fields. A `private` field is left out; a `hidden` one is described and listed in `required` like any other. A struct inside itself, 8 levels down or after the 256th struct is only `{"type": "object"}`. It is written when the program is built, so no type is read while it runs.

```kscript
struct User { name: string, age?: int }
echo User.schema->toJson(pretty: true)
```

### Tagged enums

A variant may carry a checked payload, so one type names the expected alternatives of a call. An enum with no payload stays string-backed and unchanged.

```kscript
struct Issue { id: int, title: string }
enum Lookup { found(issue: Issue), missing, pair(n: int, s: string) }
let hit: Lookup = Lookup.found(issue: {id: 1, title: "Hi"})
let title = match hit {
    Lookup.found(item) => item.title
    Lookup.pair(n, s) => "{n}{s}"
    any => "No issue"
}
echo title
```

| Rule | Result |
| --- | --- |
| `Lookup.found(issue: x)` or `Lookup.found(x)` | Builds the variant. Every payload field is required, each is checked against its declared type, and a wrong, repeated or extra field is `KS_TYPE`, `KS_DUPLICATE` or `KS_ARGUMENT` at the argument |
| `Lookup.missing` | A variant without a payload is a value. Giving it arguments is `KS_ARGUMENT` |
| `Lookup.found(item)` as a `match` arm | Binds `item` to the payload by position, inside that arm only. `any` skips a field, and reading `any` in that arm is `KS_NAME`, even when an outer `any` exists. A wrong count is `KS_ARGUMENT` and a variant of another enum is `KS_TYPE` |
| Subject typed `any` | Checked once as the enum named by the first arm, then matched. It must be a constructed or decoded variant: a plain map is `KS_TYPE` (decode it first) |
| `r.issue` outside an arm | `KS_FIELD`. A payload is read only where a variant was selected |
| `match` without a final `any` | Allowed when every variant is named (see [coverage](#a-match-covers-every-variant)). Otherwise `KS_MATCH` for an enum and `KS_SYNTAX` for an open subject |
| Map literal key `"#tag"` (other keys starting with `#` stay ordinary) | `KS_SYNTAX`. This only catches an accident. It is not a security boundary: `m["#tag"] = ...` still builds a tag in a script |

Arm results join: all arms of one type give that type, otherwise `any`. Unselected arms do not run. The value is a map holding the tag `#tag` and the payload, so `==`, `echo` and `toJson` work and `kscript describe` lists each variant's fields under `variants` and its `decode`. Typed exception payloads, the last change of plan step 06, are in [Exceptions](#typed-payloads).

#### A `match` covers every variant

A `match` over an enum, string-backed or tagged, either names every variant or ends with `any`. A closed enum needs no `any`, so adding a variant fails every `match` that has not handled it.

```kscript
enum Lookup { found(id: int), missing, stale(id: int) }
fn label(r: Lookup): string => match r {
    Lookup.found(id) => "found {id}"
    Lookup.missing => "missing"
    Lookup.stale(id) => "stale {id}"
}
echo label(Lookup.stale(id: 2))
```

| Case | Result |
| --- | --- |
| A variant is not named and there is no `any` | `KS_MATCH` at the closing `}`. The diagnostic lists `missing` (names) and `arms` (patterns such as `Lookup.found(id)`, qualified as the existing arms are). The editor's quick fix adds each as `arm => null`, and completion at an arm start offers the unnamed ones |
| Subject `Lookup?` with no `any` | `KS_MATCH`: null is not a variant, so `any` is the arm that takes it. `arms` ends with `any` |
| A bare `any` arm for an enum with a variant named `any` | `KS_ENUM` unless the variant is named as `Filter.any`: the bare word is always the catch-all |
| An arm repeats an earlier variant (`Lookup.missing` twice, `Color.red` then a bare `red`) | `KS_UNREACHABLE` at the repeated pattern |
| An `any` after every variant of a non-null subject | `KS_UNREACHABLE` at the `any`. Keep it for a nullable subject or an open input |
| A subject that is not an enum (`int`, `string`, `any` with no variant arm) and no `any` arm | `KS_SYNTAX` at the closing `}`, as before |
| A repeated `int`, `string` or `bool` literal arm | `KS_UNREACHABLE` |
| `any` subject | Checked as the enum its first arm names (a plain map is still `KS_TYPE`), then covered like any other |

`any` replaces `_` as the catch-all and as the skipped payload field. `_` still works in both places until the libraries have moved. `any =>` starts the catch-all only as an arm of a `match`; in a type position `any` is the untyped type.

There are no guards: an arm is a variant or `any`, so one variant cannot be half covered. The last arm of a closed `match` runs without a test, since earlier arms ruled out every other variant. An arm that is not a literal member (a variable holding one) covers nothing. The check is the same on the VM and the standalone executable because it runs in the compiler. ⚠️ A `match` over an enum that has a catch-all after every variant fails to compile with `KS_UNREACHABLE`; delete it.

#### Several values, ranges and blocks in one arm

```kscript
fn grade(score: int): string => match score {
    0, 1, 2 => "low"
    3..7 => "middle"
    7..=10 => "high"
    any => "off the scale"
}
var seen = 0
for score in [1, 5, 9] {
    match grade(score) {
        "high" => {
            echo "found one"
            break
        }
        any => seen += 1
    }
}
echo seen
```

| Arm | Rule |
| --- | --- |
| `1, 2 =>` | Any of the values or members. With several members, a tagged enum or union arm binds nothing |
| `3..7`, `7..=10` | `..` stops before the end and `..=` takes it, as everywhere. For `int`, `float`, `money`, `duration` and text |
| Ranges and values that overlap, or a range that holds no value | `KS_UNREACHABLE` |
| `=> { .. }` | Statements. Where the `match` gives a value, the last line is that value, also when that line is an `if` with an `else`. A block with no value there is `KS_TYPE` |
| `=> echo`, `return`, `break`, `continue`, `total += n` | One statement, on the line of the arm |
| `=> if ..`, `=> items->push(n)` | In a `match` that is a line of its own, an arm needs no braces for these (unreleased) |
| A map as an arm's value | `{key: value}` and `{}` stay maps |

See the [match tests](../tests/match_arms.rs).

#### Variants come from construction or `decode`

A variant is a value that was **constructed** (`Lookup.found(...)`) or **decoded**. A map that merely has the right keys is data, whatever it claims. The runtime marks a constructed or decoded map; the mark is never written out, so JSON, a session, the cache or a database give it up and the data must be decoded again.

| Rule | Result |
| --- | --- |
| `Lookup.decode(x)` | The one way untyped data becomes a variant. It reads the wire shape `toJson` writes, `{"#tag": "pair", "n": 1, "s": "z"}`, checks the tag and payload, drops any extra key and returns a new variant. A failure is a catchable `Type` (`catch Type => err.code`) with `code` `KS_TYPE` (not a map, no text tag, or a bad payload value), `KS_ENUM` (unknown tag) or `KS_FIELD` (missing payload field), spanned at the call. Uncaught, the run fails with that code |
| `let t: Lookup = x`, an argument, a result, a struct field, `list<Lookup>`, `Lookup?`, `Page<Lookup>`, a `hidden` field, an `any` `match` subject | Never decode. An unmarked `#tag` map is `KS_TYPE`, and a catchable failure's `path` names the field (`role`, `[0]`) |
| A typed request body (a handler parameter such as `input: NewUser`) | Decodes the enums nested in the body, like `decode`. A bad one is a 422 for that field, like any other |
| `==` | Compares the mark, so a built map never equals a variant. `===` too |
| Any write, such as `c["#tag"] = "admin"`, `merge` or `set` | Gives a new or changed map with no mark. Index assignment on a value typed as a tagged enum is `KS_TYPE` at the statement |
| A variant named `decode` | `KS_DUPLICATE` at the name. A plain string enum has no `decode` and is unchanged |
| `const` and `export const` holding a variant | Not allowed (`KS_CONST`): a variant is built at run time. Use a `let` or a function |

⚠️ This changes the first release of tagged enums: a value read back from JSON must go through `Lookup.decode(...)` or a typed body. Enums are still structural, not nominal: a variant of another enum with the same tag and payload is accepted once decoded or constructed (an explicit decode names the enum, so this needs a source-level mix-up, not data).

### Acceptance examples

- Reject `findUser()`, two choices, positional group members, duplicate labels, unknown flags and incompatible values. Highlight the offending token and offer remaining valid choices.
- Accept omitted optional groups, explicit false and dynamic flags. Test missing, null and false independently.
- After `schedule(task, at: when, ▏)`, hide both alternatives. Test caret positions before and after commas, replacement spans, inserted text, hover, signature help and no suggestions inside comments or strings.

## Single-line bodies

With `=>`, a function returns its expression or executes one statement such as `echo`. A `catch => value` attached to a function, method or type follows the same rule and returns the value. In a `try` statement it is one statement. For `if`, `else`, `for` and `while`, the arrow introduces one statement. Write `return` explicitly when leaving a function from an `if`. Keep the arrow and the start of the body on the same line as the header. A function, loop or route block with `=>` on the next line reports `KS_SYNTAX`. `kscript fmt` joins the lines. Use braces for multiple statements.

```kscript
fn square(n: int): int => n * n
for n in 0..10 {
    if n == 6 => break
    if n % 2 == 0 => continue
    echo square(n)
}
```

## Wait

`wait(2s)` pauses the script. It takes a [duration](native-types.md) of at most 15 minutes and needs no permission. A request's time limit and `--deadline` still end it, with `KS_TIMEOUT`. A function of the file with the same name is used instead.

```kscript
echo "Trying again in a moment"
wait(100ms)
```

## The computer

`os.name` is `linux`, `macos` or `windows`. `script.dir` is the folder of the file that was started; in a built program it is the folder of the program. Neither needs a permission, and a variable or import of your own named `os` or `script` is used instead. `script.dir` is for your application's files: a package gets it as an argument (`KS_GRANT`).

`os.temp` is the system's folder for temporary files, `os.user` the name of the account and `os.machine` the name of the computer. They need `--read-computer`, else `KS_GRANT`, and only your application's files can name them. `os.user` and `os.machine` are empty when the system does not say. The name of the folder gives no right to it: `--read` and `--write` do.

```kscript
echo "Running on {os.name}"
```

## Parallel blocks

`parallel { name: value, ... }` evaluates independent values and returns one record. **Its reads can run at the same time.** Entries are still evaluated in the order written, and in `host` builds the file, provider and Redis reads of later ones are started early ([limits](security.md#reading-ahead)). Calculations are not sped up: only the experimental `parallel-exec` build feature joins those, in `kscript run` ([plan](../plans/plan-runtime.md#1-join-independent-expressions-within-one-scope)). Use a block for two or more slow reads. For small local files it costs slightly more than it saves.

```kscript
fn heading(title: string): string => "Issue: {title}"
fn estimate(title: string): int => title.length + 2

let title = "Login"
let summary = parallel {
    heading: heading(title),
    estimate: estimate(title)
}
echo "{summary.heading} ({summary.estimate})"
```

| Rule | Detail |
| --- | --- |
| Order | Entries are evaluated as written. The first failure stops the block and no record is returned. ⚠️ A read of a later entry may have been sent by then, so an entry cannot guard another: check first, then open the block |
| Result | Each field keeps its own type. An unknown field is `KS_FIELD` |
| Names | At least one entry, each name once (`KS_DUPLICATE`). An entry cannot read a sibling |
| Independence | An entry that reads or assigns a `var`, writes output, uses a host operation other than a listed read, or calls a function value or contract method is `KS_PARALLEL`. Calls to declared functions are followed |
| Reads | An entry may call a library that reads a file (`hostRead`, `hostReadBytes`), measures text (`hostByteLength`) or asks the service provider for a read (`hostServiceRead`: a SQL `SELECT`, or HTTP `GET` or `HEAD`) or Redis for one (`hostRedisRead`: `GET`, `EXISTS` or `PING`). The grants are those needed outside a block ([limits](security.md#reads-in-parallel-blocks)) |
| Limits | All entries spend the same request budget |

The check is conservative: what it cannot prove, it refuses. A callback written in place, such as `items->map(fn(x) => x + 1)`, is allowed. `parallel` is contextual: it stays an ordinary name elsewhere, and an import named `parallel` keeps its library block.

## Spawn and await

`let t = spawn work()` starts a value, and `await t` reads it. The work follows the rules of a [parallel entry](#parallel-blocks): pure work and reads only. `spawn`s on lines one after another start their reads together. Calculations do not run at the same time.

```kscript
fn total(rows: list<int>): int => rows->sum()

let a = spawn total([1, 2])
let b = spawn total([3])
echo await a + await b
```

| Rule | Detail |
| --- | --- |
| Reading | Only `await` reads what `spawn` gave. `spawn` stands only as the value of a `let` |
| Ending | The work ends where it is spawned, so nothing is left running at the end of a scope |
| Failures | A failure of the work comes out at the `spawn`. Write `catch` there, as in `spawn work() catch Math => 0` |

Both words are contextual and stay ordinary names elsewhere.

## Script arguments

A script's `main` receives the words typed after the file's name. Its parameters say what each word must be.

```kscript
enum Style { plain, loud }

fn main(name: string, times: int = 1, style: Style = plain) {
    for i in 0..times {
        echo style == Style.loud ? name->upper() : name
    }
}
```

```sh
kscript hello.kscript Joan                      # Joan
kscript hello.kscript Joan --times 2            # Joan, two times
kscript hello.kscript --style=loud --name Joan  # JOAN
kscript hello.kscript --help                    # what the script takes
```

The words are the same for `kscript run hello.kscript Joan`, the production command and a program from `kscript build`: `./hello Joan --times 2`.

| Parameter | How to give it |
| --- | --- |
| Any | By name: `--times 2` or `--times=2` |
| `name: string`, must be given | Also in order, without its name |
| `out?: string` or `out: string?`, may be left out | Also in order, after all that must be given. `null` when left out |
| `times: int = 1`, has a default | By name only |
| `loud: bool = false` | A flag: `--loud`, or `--loud=false`. It never takes the next word. A `bool` that must be given can also stand in order as `true` or `false` |
| `files: list<string>` | Every word that is left, or by name once for each item. It stands after the other parameters without a default. One that must be given needs at least one item, and the optional ones are then by name only |
| `(email: email \| phone: string)` | By name, one of them |
| `style: Style`, an enum | The case's name |
| `seats: Seats`, a refined type | Its text, checked by its rules |
| `wait: duration`, `price: money`, `to: email` and other native types | As [`->to…()`](native-types.md) reads it: `90s`, `GBP12.50`, `a@b.co` |
| `any`, `map`, `bytes`, a struct, a union, a tagged enum, a function or a sealed type | `KS_SIGNATURE` while compiling |

| Rule | Detail |
| --- | --- |
| Checks | All words are checked before any code runs, also before the statements above `main`. A wrong one stops the program with `KS_USAGE` and exit code 2. The JSON has `reason`, `argument` and `needs` |
| A value with a dash | `-5` and `-` are values. For others write `--name=-x`, or put the word after `--` |
| `--` | Every word after it is a value without a name, whatever it looks like |
| Options of KScript | `--read`, `--exec`, `--env` and the others in `kscript help run` keep their meaning wherever they stand before `--`, in a built program too. The script cannot see them. A parameter with the name of one is `KS_SIGNATURE`, so `readEnv` is refused as well |
| A name nobody declared | Always `KS_USAGE`, with the nearest name. `--raed data` never becomes a word of the script |
| No `main`, or one without parameters | The script takes no words, and one is `KS_USAGE` |
| Size | At most 10,000 words and 1 MiB together. They must be UTF-8 |
| `hidden` | Never repeated in a message or in the help, and neither are the `oneOf` and `not` values of its type. [Other programs can see it](security.md#script-arguments), so prefer an environment variable |
| Not the entry | An imported `main`, tests, exported commands and requests to a web entry receive no words |

### Exit code

A `main` that returns `int` chooses the exit code of the program.

```kscript
fn main(): int {
    let failed = 2
    echo "{failed} checks failed"
    return failed > 0 ? 1 : 0
}
```

| `main` returns | Exit code |
| --- | --- |
| `int` from 0 to 255 | That number. The JSON result of `kscript run` has it as `exitCode` when it is not 0 |
| Another `int` | `KS_EXIT`, with exit code 3 |
| `null` from an `int?`, or a `main` that does not declare `int` | 0 |

KScript itself ends with 2 for wrong usage and 3 for an error, so 1 and 4 upwards are free for your own meaning. A service that answers requests ignores the number.

## Expressions and control flow

A statement ends with its line, unless the next line goes on from it.

| The next line starts with | It is |
| --- | --- |
| `.`, `?.`, `->`, `*`, `==`, `??`, `and` and other operators | The same statement |
| `+` or `-` and then a space | The same statement: `total` then `- 2` |
| `-2` or `-x`, with no space | A value of its own, such as the last line of a block that gives it |

A statement that is only a value does nothing, so it is `KS_NO_EFFECT`: a name, a literal, `-2` or a comparison alone on a line. A line that can stop the run stays: a call, an index, a field, arithmetic on names and `x ?? throw`. So does `null`, which says "do nothing". In the shell, the last value is shown. See the [tests](../tests/no_effect.rs).

`if … else` is an expression when each branch is a single value in braces. It needs an `else`. Keep the ternary for one-line cases. An `else if` chain is a flat list of branches, so its length is limited only by the source size.

```kscript
let n = 7
let size = if n > 5 { "big" } else { "small" }
echo if n < 0 { "negative" } else if n == 0 { "zero" } else { "positive" }
echo n > 5 ? "big" : "small"
```

Write the logical operators as words: `and`, `or` and `not`. The symbols `&&`, `||` and `!` report `KS_SYNTAX`. The diagnostic's `replacement` field holds the word, and `kscript fmt` rewrites them. A condition must be a `bool`. `if 1 => …` reports `KS_TYPE` with `expected` and `actual` fields. `==` and `!=` between types that can never be equal, such as an `int` and text, report `KS_TYPE`. Two optional types may both be `null`, so `int? == string?` is allowed. A `match` needs a final `any` arm. Without one it reports `KS_SYNTAX` with `expected: "any"` at the closing brace.

`catch` and `finally` are reserved words, so a bare `return` can be followed by a handler on the same line: `try => return catch => echo "failed"`. The other reserved words are `true`, `false`, `null`, `not`, `let`, `var`, `const`, `if`, `else`, `while`, `for`, `fn`, `break`, `continue`, `return`, `echo`, `export` and `import`.

### Loops

`for` iterates a list's items, a map's keys in the order they were written and a string's characters. `for key, value in map` gives each entry. A value of type `any` is checked when the loop starts.

```kscript
for c in "ab" { echo c }
for key, value in {b: 1, a: 2} { echo "{key}={value}" }
for i in 3..0 by -1 { echo i }
for i in 0..=6 by 3 { echo i }
```

A range counts up. A reversed range such as `3..0` is empty, in a loop and as a list. Count down with an explicit step: `by -1` visits 3, 2 and 1. The step is a nonzero integer literal, and the sign chooses the direction.

#### A loop over something that comes in parts

⚠️ Needs a KScript newer than 0.16.0.

A `struct` with a method `part()` gives its items some at a time, such as the lines of a long file or the pages of a list. The loop asks for the next part when it needs one and holds one part at a time.

```kscript
struct Page { items: list<string>, rest: Pages }
struct Pages {
    number: int = 1
    fn part(): Page? {
        if this.number > 2 => return null
        return Page(items: ["{this.number}a", "{this.number}b"], rest: Pages(number: this.number + 1))
    }
}

for row in Pages() { echo row }
```

This prints `1a`, `1b`, `2a` and `2b`.

| Rule | Behaviour |
| --- | --- |
| Shape | `fn part(): Part?` without parameters. `Part` is a struct with `items: list<T>` and `rest` of the struct's own type. Another shape is `KS_TYPE` at the loop |
| End | `part()` gives `null`. A part without items is no end |
| `break`, `continue` | `break` leaves the whole loop, `continue` goes to the next item |
| A second loop | Starts from the value you give it, so from the beginning again |
| Value of type `any` | Loops over the names of the fields, as for every struct without `part()` |

Tests: `tests/part_loops.rs`.

### Output

`echo` prints one line. The text goes out while the program runs, so there is no limit on how much a program prints. [What that means for a service](security.md#memory-budget).

| Case | What happens |
| --- | --- |
| When | The first line goes out at once. Others are gathered and written at 8 KiB, after 50 ms even while the program computes (checked every 1,024 steps), before any call to the host (a request, a process, a file) and at the end |
| Failure | What was printed before it is there. The code goes to standard error, with exit code 3, and the [message of an uncaught `throw`](errors.md#uncaught-errors). For `kscript FILE` without a terminal that is the JSON document with `diagnostics`. When nothing was printed, that document is the output |
| Nobody reads any more (`app \| head -1`) | `KS_IO`, which ends the program unless it catches it. A service goes on. At most 256 KiB waits for its reader, and requests wait a second for one that is too slow. Then output is dropped until the reader has caught up. Only what it reads, at 4 MiB a second, earns more time. The same holds for its log on standard error |
| `--workers` | Every worker prints. A write holds whole lines |
| `kscript serve` | Standard output, as above. Not with `--json` |
| JSON result (`kscript run`, `--json`) | One document, so `output` comes at the end. Past 1 MiB it is the last whole lines that fit, and `omittedBytes` counts what came before. Without `omittedBytes`, `output` is all of it. A failed run has only `diagnostics`, as before |
| Tests and `kscript bench` | They keep all output, at most 1 MiB (`KS_RESOURCE_LIMIT`) |
| The debugger | It shows what is printed at once, without a limit |

### Strings

Double-quoted strings interpolate `{expression}`. Their escapes are `\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r`, `\t`, `\uXXXX` (with surrogate pairs), `\u{X}` with one to six hexadecimal digits, and `\{` and `\}` for literal braces. Any other escape reports `KS_SYNTAX`. An interpolation that never closes, such as `"a {{ b"`, reports `KS_SYNTAX` at its opening brace. Single-quoted strings never interpolate and only escape `\'` and `\\`.

A text block ends at the same number of backticks that opened it. Open it with four to hold a block of three, such as a Markdown file with code in it. A source file may start with a byte order mark and may have Windows line ends.

### A block read as a type

Write a type after `json` on the fence line. The value of the block is that type, not text.

````kscript
struct Repo {
    name: string
    stars: int with { min: 0 }
}

let repo = ```json Repo
{"name": "kscript", "stars": 12}
```
let all = ```json list<Repo>
[{"name": "a", "stars": 1}, {"name": "b", "stars": 2}]
```
echo "{repo.name} {repo.stars + 1} {all.length}"
````

This prints `kscript 13 2`. The program reads the block as `text->parseJson()` into that type does, so extra keys are dropped. `kscript check` reads it too and reports a block that does not fit.

| Block | `kscript check` says |
| --- | --- |
| Not JSON | `KS_BAD_JSON`, at the place where reading stopped |
| A field is missing, of another type or breaks a rule | `KS_FIELD`, `KS_TYPE` or `KS_REFINEMENT`, with the path, at the type on the fence line |
| A type with a `check:` function | The other rules are checked. The function runs when the program does |
| A type with a `tidy:` function | Only the JSON is read. The type is checked when the program runs |

Only a `json` block takes a type. The type is one that a `let` can write, without `set<T>`. A file that imports a library's block as `json` cannot write one (`KS_TYPE`). The block is no constant and no default. Tests: `tests/json_types.rs`.

### A slash

| Where | A `/` is |
| --- | --- |
| After a name, a number, text, `)`, `]` or `}`, also on the next line | Division: `total / n / 2` |
| Where a value starts: after an operator, `(`, `[`, `,`, `:`, `=>`, `return`, `echo`, `not`, `if`, `while`, and `in`, `and` or `or` between two values | A [pattern](native-types.md#regular-expressions): `let word = /^[a-z]+$/i` |
| In a call that is no method, when it runs up to `,`, `)` or the end of the line | A [route](#typed-route-literals): `get(/users/:id<int>, show)`. `/cat/` and `/cat/i` are patterns where no route is expected |
| Anywhere else | `//` and `/*` start a comment |

A pattern ends at the first `/` on its line that is not `\/` and not inside `[ ]`. Text in it is never filled in. In a plain call, write a comma in a pattern as `/\,\s*/` or `/a\, b/`, because the route could end there. Write a long pattern as text and `->toRegex("x")`.

## Exceptions

A `catch` can select a failure by type and bind it with `as`. A capitalised word filters by type, so `catch Custom { }` handles only `Custom`. A lowercase word binds every failure under that name, so `catch failure { }` handles all of them. `kscript check` reports `KS_CATCH` when a lowercase word matches a thrown or declared type apart from case, such as `catch custom` for `Custom`. `throw Name "message"` needs the capitalised type. `throw "message"` alone has the type `Error`. Use `cause` to preserve the original failure when reporting a more specific one. A bare `throw` in a handler rethrows the caught failure. A `finally` block runs on the way out, including on `return`, `break` and `continue`.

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

The output is `done`, `21`, `done`, then `Invalid age`. Expression recovery uses `err` for the caught value and evaluates the fallback only on a match. Use `catch => fallback` for any catchable failure. The `??` operator handles null, so `value ?? throw Network "Missing response"` raises a failure only when the value is absent.

### Ctrl+C

Ctrl+C on a script or a built program runs each `finally` on the way out, then ends it with exit code 130. No `catch` takes it.

```kscript
try {
    echo "working"
} finally {
    echo "tidied"
}
```

| Rule | Detail |
| --- | --- |
| Which programs | One with a `finally`, run as `kscript FILE`, `kscript run FILE` or built. Without one, Ctrl+C ends the process by the signal, as before |
| Rights | Those of the script. A `finally` can do what it could do before |
| Time | 5 seconds from the signal. Then the process ends, also in the middle of a `finally` |
| A second Ctrl+C | Ends at once |
| A program that the script started | It is stopped with the wait for it. One that a `finally` starts has what is left of the 5 seconds |
| A wait | `sleep`, a question and a transfer end for it, so `finally` has its time. A call that cannot be ended holds the program until it returns or the 5 seconds are over |
| Not covered | SIGTERM and SIGHUP, a site, a built worker that runs jobs, which [finishes its job](queues.md) instead, `kscript test`, `shell`, `schedule` and `worker` of the developer CLI, and a run whose environment has `steps` or `services` |

A `finally` that is already running is stopped too, and then the ones around it run. A `finally` that throws replaces the stop with its error, and a `catch` around it may take that: the program still ends with 130, at the latest after the 5 seconds. Tests: `tests/ctrl_c.rs`.

### Typed payloads

`error Name { field: Type }` declares a failure with a checked payload. It is a record with `type` (the name), `message`, an optional `cause` and your fields, so a refined or enum field is checked like any other. `throw Name "message" { field: value }` (or `throw Name(message: "...", field: value)`) checks every field where it is thrown, and `catch Name as e` binds `e` as that record.

```kscript
type IssueId with [string] { min: 2 }
error MissingIssue { id: IssueId, tries: int }

fn find(id: IssueId): int {
    throw MissingIssue "Issue missing" { id: id, tries: 3 }
}
try {
    find("ab")
} catch MissingIssue as e {
    echo "{e.id} after {e.tries}: {e.message}"
}
echo find("cd") catch MissingIssue => err.id
```

The output is `ab after 3: Issue missing`, then `cd`.

| Rule | Detail |
| --- | --- |
| Declaring | Top level only, `export error Name { ... }` to share. Names start with a capital. `type`, `message` and `cause` are reserved fields (`KS_DUPLICATE`), as are the names `Type` and `Validation`, which the runtime throws itself. At most 16 fields |
| Message and values | `error OutOfStock(status: 409, message: "Out of stock") { left: int = 0 }`, then `throw OutOfStock` needs neither (unreleased). A value is written out: a number, a text, `true`, `false`, `null`, `[]` or `{}` (`KS_CONST`). Brackets with only `message:` need no status |
| Status | `error Name(status: 409, exposed) { ... }`, with the braces only if there are fields. A number or a constant such as `http.conflict`, from 400 to 599 except 405 and 500 (`KS_REFINEMENT`, or `KS_CONST` for a computed one). `exposed` without a status is `KS_MISSING`. With `exposed` a field that may hold anything is `KS_EXPOSE`, by the rule of [exposed models](#exposed-models). `retryAfter` is a `duration` or an `int` (`KS_TYPE`). [What a visitor gets](errors.md#tell-a-visitor-of-a-site) |
| Families | `error FileMissing extends Storage { path: string }` (unreleased). One parent: a declared error, `lib.Name`, or `BadRequest`, `Conflict`, `IO`, `Index`, `Math`, `NotFound`, `TooManyRequests`, `Type`, `Unauthorized`, `Unavailable`, `Validation`. A child has its parent's fields and values. A name that is neither, a circle and `Forbidden` are `KS_TYPE` |
| Catching a family | `catch Storage as e` also takes every child. `e` has the parent's fields, `e.type` says which it is, and a bare `throw` sends the child on whole. A catch of the child goes first. After its parent's it is `KS_UNREACHABLE` |
| A child's status | A child without `status:` answers with its parent's, also with `exposed`. A child of `NotFound` answers 404, `BadRequest` 400, `Unauthorized` 401, `Conflict` 409, `Validation` 422, `TooManyRequests` 429 and `Unavailable` 503 |
| Who has the status | The value that `throw Name` made, also after a `catch` that throws it on, from `parallel` or from an add-on. A copy with a changed entry, a parsed document and a map that only claims the `type` have none |
| Throwing | A missing field is `KS_FIELD`, an undeclared field is `KS_FIELD` at its name, a wrong type is `KS_TYPE`, a broken refinement is `KS_REFINEMENT`. A literal that fails is reported at the throw. Throws of undeclared names stay as before |
| Catching | `catch Name as e` and `catch Name =>` check the failure against the declaration, then type `e` and `err`. `catch A \| B` and a lowercase name bind an untyped map as before. `cause` keeps the original failure, a bare `throw` in a typed handler rethrows the checked copy (declared fields only) and `finally` runs once |
| Other modules | Write `lib.NotFound` in `throw` and `catch` for an exported error. A private or unknown one is `KS_TYPE` (Unknown or private type), as for a type. The failure's `type` stays `NotFound` |
| Forged failures | A thrown map that only claims the name is checked where it is caught: a mismatch is a fatal `KS_TYPE` or `KS_FIELD` and no handler runs. Two modules that declare the same error name share one `type` text, but are two errors: see the next row |
| Same name, two errors | A `catch` goes by the declaration (unreleased). `catch Name` takes the `Name` this file declares and `catch lib.Name` that of the import, each with its children, never another of the same name. A map that no declaration made, such as one from JSON, a queue or another process, has only its `type` text and is taken by that name. A name that this file declares nowhere takes every error of that name |
| Enums in a payload | A tagged enum field needs a constructed or decoded variant, so a value that crossed JSON must go through `Enum.decode` before it is thrown |
| Editor | `describe` lists the declaration with `kind: "error"`, and completion after `e.` offers the payload fields. `throw` and `catch` complete declared error names, and `throw Name` completes its unused fields. Hover, definition and rename reach the name after `throw` and `catch` |
| Not changed | Natives, the host and workers throw `Type`, `Validation` and the library types as before, and fatal codes stay fatal. A payload's fields never appear in a diagnostic. The `message` appears in one place: [what a person sees](errors.md#uncaught-errors) when nothing catches it |

### Lists and generic functions

`list<T>` is the list type: `list<int>`, `list<Book>`, `list<list<int>>`. The item is one type (no `|`, `?` or generics inside). `T[]` is `KS_RENAMED`; the editor offers the `list<T>` fix. A list of a declared type checks every element at each boundary.

A function declares type variables after its name. A bound after `:` limits the type and lets the body use its fields.

```kscript
interface Named { name: string }

fn first<T>(items: list<T>): T? => items[0]
fn title<T: Named>(item: T): string => item.name
```

The call site infers the variables from its arguments and receiver, then checks the returned value against the inferred type, so a refinement or record is never trusted unchecked. Type variables are erased: inside the body a variable is its bound, or `any`. A variable no argument fixes is `any`, except in a result `T?` ([below](#a-result-of-the-type-you-ask-for)), and two different types for one variable are `KS_TYPE`. A list literal has no element type, so infer from typed variables.

A callback parameter may name a type variable: `fn find<T>(self: list<T>, test: fn(T): bool): T?`. Each variable the arguments before it fixed becomes that type, so `fn(i) => i.closed` reads `Issue` fields and a callback for another type is `KS_TYPE` at the callback. A variable no earlier argument fixed is `any`, so a callback result variable is not inferred yet. Put the list first. A list method over any element type is written `self: list<T>` and applies to a typed list. A callback result variable is still not inferred. Tests: `callback` in `tests/generics.rs`.

A function that reads stored data can end its result in `catch` and a parameter of the same type (unreleased). The call checks the result as a request body is checked. When it does not fit, the caller gets that argument.

```kscript
struct Basket { items: list<int> }

fn read<T>(text: string, fallback: T): T catch fallback {
    return text->parseJson() catch Type => fallback
}

let empty = Basket(items: [])
echo read('{"items": [7, 9]}', empty).items.length
echo read('{"items": "x"}', empty).items.length
echo read("5", 0) + 1
```

This prints `2`, `0` and `6`. Without `catch fallback` the second line ends the program with `KS_TYPE`. The result is one type variable without a bound, and the parameter has no default. A type that data cannot become is `KS_TYPE` at the call.

A declared type decides what is read: `let count: int? = read("[1]", null)` is `null`, and `let ids: list<int> = read('["x"]', [])` is `[]`. The argument must fit that type. Null without a declared type is `KS_TYPE`, because it does not say what to read.

| | `T catch fallback` after the parameters | `catch Name` after a call |
| --- | --- | --- |
| Acts on | A result that does not fit the caller's type | An error of that name |
| An error thrown in the body | Reaches the caller | Is handled |

Tests: `a_result_that_does_not_fit_is_the_fallback`, `a_declared_result_is_what_a_fallback_reads` and `an_error_in_the_body_is_not_a_fallback` in `tests/generics.rs`.

### A result of the type you ask for

A function that reads untyped data can give it the type that its caller asks for.

```kscript
struct Cart { items: list<int> }
fn read<T>(text: string): T? => text->parseJson()

let cart: Cart = read('{"items": [7]}') ?? {items: []}
let old: Cart? = read('{"items": "seven"}')
echo "{cart.items.length} {old == null}"        // 1 true
```

| Rule | Detail |
| --- | --- |
| When | The result is `T?` and no argument says what `T` is. `T` is then the type of the place: a typed `let` or `var`, an argument, a field or a result, also with `?? other` behind the call |
| A value of another type | `null`, never an error |
| No typed place | `any`, as it is |

Check: `cargo test --locked --all-features --test it -- generics::a_result_no_argument`.

### Generic records

```kscript
struct Issue { title: string }
struct Page<T> {
    items: list<T>
    next: string? = null
    fn size(): int => this.items.length
}
let issues: list<Issue> = [{title: "a"}, {title: "b"}]
let page: Page<Issue> = Page(items: issues)
echo page->size()
fn latest(): Page<Issue> => Page(items: [])
echo latest()->size()
```

| Rule | Detail |
| --- | --- |
| Declaring | `struct Page<T, U>` takes up to 8 capitalised, distinct variables. A bare `Page` in a type is `KS_TYPE` |
| Writing a type | `Page<Issue>` only where a type is written: fields, parameters, results, `let`, `list<Page<Issue>>`, `orm.Page<orm.Issue>`. An argument is one plain type: `?`, `\|`, `hidden` and `fn(..)` are `KS_TYPE`. A wrong count is `KS_TYPE` |
| Constructing | Always `Page(...)`. The slot (`let`, argument, field, result) fixes `T` first, then the arguments. Nothing fixing `T` is `KS_TYPE` at the call: `Page(items: [])` needs a slot. An empty list or `null` says nothing about `T` |
| In a library's verb | [`Paged<Self>`](#query-fields) holds the caller's own records |
| Not a call spelling | There is no `Page<Issue>(...)`. A second ordering comparison, `a < b > c`, is `KS_SYNTAX` at the second operator (it never worked: a `bool` is not ordered), so type arguments cannot be misread as one. `a < b`, `(a < b) in flags` and `a < b in flags` are unchanged, and typed route literals `/x/:y<z>` are untouched |
| Instances | One rule per (declaration, arguments), shared by every module that writes it. Rules are data, so the VM and standalone builds check `Page<Issue>` as any record: a bad nested item is `KS_FIELD` at `items[1].title` in both |
| Code | Methods and the constructor compile once with `T` as `any`, like generic functions. A call substitutes the receiver's arguments into the result and checks it |
| Variance | Invariant. `Page<Issue>` into `Page<Summary>` is `KS_TYPE`. A value of unknown type is checked at the instance |
| Generic functions | `fn firstOf<T>(p: Page<T>): T?` matches an instance, and `fn single<T>(x: T): Page<T>` returns one |
| Contracts | An instance meets a contract by shape, so `interface Store { fn list(): Page<Issue> }` takes a real and a fake store |
| Limits | 256 instances per declaration (`KS_LIMIT`). A declaration naming itself with other arguments (`next: Node<list<T>>`) is `KS_TYPE`; `next: Node<T>?` is fine |
| Editor | `describe` lists `Page<Issue>` with its filled-in fields and `Page` with its `parameters`. Completion offers declared types inside `Page<` and the fields of a `Page<Issue>` value |

Not built: explicit arguments in an expression, bounds on a struct variable, generic contracts, generic `type` and aliases, `map<K, V>`, `with [...]` on or naming a generic record, `requires` naming `T`, generic models, `json` mapping a bare generic, optional, union or function type arguments, function-typed fields that name `T`, and completing fields of `page.items[0]`. Tests: `tests/generics.rs` and `tests/completion.rs`.

### Test assertions

Use `assert(condition)` only in a file ending in `.test.kscript`. A false condition stops that case with `KS_ASSERT`. For a comparison the [report](testing.md#when-a-test-fails) shows both sides. The [runner](guide.md#add-a-test) continues with the other cases. A production file cannot import a test module or call the built-in, even inside an unused function or an unreachable branch. The compiler and language server report `KS_TEST_ONLY` at the call. A test importing a library does not change the library's status.

Use a [refined type](native-types.md) for a value constraint. For a decision involving several inputs, return a result, use a policy or throw a descriptive error the caller can handle.

```kscript
type Seats with [int] { min: 1, max: 50 }

fn reserve(count: Seats, available: int): int {
    if count > available => throw SoldOut "There are too few seats left"
    return available - count
}
```

A handler can filter with `catch err when err.type == "Validation"` or match multiple types with `catch Network | Offline as e`. The [exception tests](../tests/methods.rs) also show a function-level handler and a conditional `throw if` with a field block.

```kscript
fn risky(): int { throw Custom "failed" }
fn f() => risky()
catch => 1
echo f()
```

The output is `1`. The function-level handler returns its value.

### Fatal failures

| Failure | Which `catch` takes it |
| --- | --- |
| A `throw` of text, or of a value with text `type` and `message` | Any |
| `KS_TYPE` from a method call such as `"x"->toInt()`, a value checked in front of a `catch`: [a typed binding or a record for a model library](#catchable-typed-boundary), and [the result of a `fn` with a written result type](#a-result-that-its-caller-can-catch) | Any, as `Type` |
| [A file that is missing, taken or refused, and a program that ran too long](errors.md#catch-what-goes-wrong-outside): `KS_FILE_MISSING`, `KS_EXISTS`, `KS_NOT_EMPTY`, `KS_IO`, `KS_FILE_CHANGED`, `KS_PROCESS_TIMEOUT` | Any, as `FileNotFound`, `FileExists`, `IO`, `Conflict` or `Timeout` |
| [A mistake in a value](errors.md#catch-a-mistake-in-a-value): `KS_INDEX`, `KS_KEY`, `KS_DIV_ZERO`, `KS_OVERFLOW`, and a field, method or operator on null | Only one that names `Index`, `Key`, `Math` or `Null` |
| Calls nested more than 1,000 deep, a value nested too deeply to check, a pattern with too much work: `KS_RESOURCE_LIMIT` | Only one that names `Limit`. The same code from any other limit is fatal |

Every other runtime diagnostic is fatal. No `catch` or `finally` runs, and the program stops with that code. [Ctrl+C](#ctrlc) is no failure: it runs `finally` and no `catch`. When nothing takes one of the failures above, the program stops with the code in the table. For example `echo (1 / 0) catch => 5` fails with `KS_DIV_ZERO`, and `echo (1 / 0) catch Math => 5` prints 5. The [language tests](../tests/language.rs) check that this list covers every code the VM and host services return.

| Area | Fatal codes |
| --- | --- |
| Arithmetic | `KS_DIV_ZERO`, `KS_OVERFLOW`, `KS_OPERATOR`, `KS_COMPARE`, `KS_NUMBER`, `KS_DECIMAL` |
| Access | `KS_INDEX`, `KS_FIELD`, `KS_KEY`, `KS_METHOD`, `KS_MISSING`, `KS_ARGUMENT`, `KS_CALL` for a function value from another execution, `KS_GROUP_CONFLICT`, `KS_EXPECT_BOOL`, `KS_BLOCK_METHOD` |
| Values | `KS_TYPE` outside a method call or a catchable typed boundary, `KS_MONEY`, `KS_MONEY_PRECISION`, `KS_CURRENCY`, `KS_DURATION`, `KS_DURATION_PRECISION`, `KS_HANDLE`, `KS_EMAIL`, `KS_UUID`, `KS_UUID_VERSION`, `KS_UUID_VARIANT`, `KS_IP`, `KS_IP_VERSION`, `KS_CIDR`, `KS_MAC`, `KS_PORT`, `KS_HEX`, `KS_SLUG`, `KS_DATE`, `KS_DAYS`, `KS_DATETIME`, `KS_SEMVER`, `KS_SEMVER_RANGE`, `KS_REGEX`, `KS_ENUM`, `KS_REFINEMENT`, `KS_CHECK` for a [`tidy:` or `check:`](#your-own-tidying-and-check) that cannot run here, `KS_HIDDEN`, `KS_PRIVATE` (a private field, catchable at a typed boundary) |
| Failures | `KS_THROW` for an uncaught failure or a thrown value that is neither text nor has text `type` and `message`, `KS_ASSERT` |
| Limits | `KS_VALUE_LIMIT`, `KS_RESOURCE_LIMIT`, `KS_MEMORY`, `KS_STEP_LIMIT`, `KS_TIMEOUT`, `KS_PROCESS_TIMEOUT`, `KS_CANCELLED` |
| Host services | `KS_GRANT`, `KS_USAGE` for a flag that a service cannot have, `KS_PROGRAM`, `KS_START`, `KS_IO`, `KS_UTF8`, `KS_EXISTS`, `KS_FILE_MISSING`, `KS_FILE_CHANGED`, `KS_EDIT`, `KS_NOT_EMPTY`, `KS_ASK`, `KS_STREAM`, `KS_SERVE`, `KS_SERVICE`, `KS_SQL` for built SQL sent to `kscript/service`, `KS_READ_ONLY`, `KS_CLEANUP`, `KS_COPY`, `KS_SOURCE`, `KS_DESTINATION`, `KS_ENTROPY`, `KS_TEST_ONLY` |
| Entry | `KS_EXIT` for an [exit code](#exit-code) that is not from 0 to 255 |
| Internal | `KS_STACK`, `KS_INSTRUCTION`, `KS_CRASH` when KScript itself fails, and `KS_OUTPUT` or `KS_RETURN` from a tool handler |

### Catchable typed boundary

A typed `let` or `var` whose value ends in a `catch` that admits `Type` (`catch Type` or a bare `catch`) checks the input inside that handler. A failed conversion, missing field or refinement breach becomes a `Type` failure instead of a fatal code. The binding's handler may end the function with `=> return value`.

```kscript
type Pages with [int] { min: 1, max: 5000 }
interface NewBook { title: string, pages: Pages }

fn parse(input: map): string {
    let book: NewBook = input catch Type => return "{err.path} must be {err.expected}"
    return book.title
}
echo parse({title: "Dune", pages: 0})
```

The output is `pages must be Pages`. `err` has `type` (`Type`), a fixed `message`, `code` (such as `KS_FIELD`, `KS_TYPE` or `KS_REFINEMENT`), `path` and `expected`. `path` names the first failing declared field, dotted for nested interfaces, and is empty when the whole value is wrong. `expected` is that field's declared type, such as `Title` or `list<int>`. Both come from declarations, never from the input. `errors` lists every failing field as `{code, path, expected}`, at most 64, so one reply can report them all. An entry for a broken rule adds [`rule` and `message`](#your-own-message-for-a-rule). Its first entry is the field `path` names. A fallback value is checked outside the handler, so a fallback of the wrong type stays fatal. Without such a `catch`, with a handler such as `catch Validation`, or for a limit such as `KS_RESOURCE_LIMIT` past depth 48, the boundary stays fatal. `return` in a recovery is accepted only as the handler of a whole binding and reports `KS_RETURN` elsewhere. A conversion overflow such as an oversized money amount is caught here too, as `KS_OVERFLOW`. A map or list literal is checked as one value, so a failing field is caught. Text is not parsed into numbers here: `"12"` for an `int` field is `KS_TYPE`. [`T.fromForm`](#read-a-form) reads the text of a form. Inside a block handler the binding's `catch` answers first, so an F9 `fail` hook sees the failure only if the handler rethrows it. The [boundary tests](../tests/boundary.rs) run every case on the VM and standalone.

A record [given to a model library](#query-fields), and a `Self` or `Paged<Self>` that comes back, is checked by the same handler. The binding needs no type: `let saved = Note->add(id: next, title: form.title) catch Type => return invalid(err.errors)`.

| Case | Result |
| --- | --- |
| A value the compiler cannot know breaks a field or a rule | `err` as above. An entry for a rule between fields adds `fields` |
| Order | Every argument runs first, then the check. The library's function does not run |
| A chain or several calls | The first failing call ends the expression |
| A mistake the compiler can see | Still an error while compiling |
| A call inside a function the expression calls, or inside a `fn` value | Not caught here. That call needs its own `catch` |
| `catch Validation`, or no `catch` | Fatal, with the same code |

### Local limits

A function, method or script can hold 4,096 local slots live at once. Slots of a block's locals are reused when the block ends, so 4,097 `let` statements in separate blocks compile. 4,097 bindings live in one scope fail with `KS_LIMIT`. Parameters, loop counters and handler state count as live slots.

### Local functions and type-level handlers

A local `fn` expression can use an enclosing binding. Only the chosen `match` arm runs. Here `press("ok")` returns 12 and the second call recovers the message `Unknown key`.

```kscript
let prefix = "Unknown "
let press = fn(button) => match button {
    "ok" => 12
    any => throw Validation "{prefix}{button}"
}
echo press("ok")
echo press("key") catch Validation => err.message
```

Attach a `catch` directly to a function or method for a local recovery rule. A handler after the closing brace of a type runs for failures its methods leave unhandled or rethrow. It can access the receiver through `this`.

```kscript
fn fetch(key: string) {
    if key == "" => throw NotFound "missing key"
    throw Network "offline"
}
interface Reader {
    fallback: string
    fn read(key: string) => fetch(key)
    catch NotFound { return "missing" }
} catch Network as err {
    if this.fallback == "" => throw
    return this.fallback + ": " + err.message
}
let reader = Reader(fallback: "cached")
echo reader->read("")
echo reader->read("news")
```

The method returns `missing` for the empty key. The type handler returns `cached: offline` for the network failure. With an empty fallback it rethrows the failure to the caller.

A `fn` declaration inside a block is sugar for a local function value. It keeps the declared form's typed parameters and can use enclosing bindings. A local function that calls itself needs a written result type. It reads enclosing bindings as they are where it is called from outside, and cannot change them (`KS_IMMUTABLE`). It can be passed on, as in `->filter(even)`.

A local function or an `fn` value with no written result may end without one, or `return` alone, and then gives `null`: `xs->map(fn(x) { echo x })`. A written result is given on every path.

```kscript
const limit = 5
fn describe(n: int): string {
    fn cap(m: int): int => m > limit ? limit : m
    return "capped at {cap(n)}"
}
echo describe(9)
```

A declared function can read a top-level `const` whose value is a scalar literal, as `limit` shows. Other top-level bindings stay private to the script body.

## Guards on functions

`->can(policy)` on a function asks `policy` before the body runs, on every call: direct, through a function value or `any`, `value->method()`, an import, a contract, a route or a component action.

```kscript
struct User { admin: bool }
fn canDelete(me: User): bool => me.admin
fn delete(me: User, id: int): string->can(canDelete) => "deleted {id}"

echo delete({admin: false}, 1) catch Forbidden => "403"
```

| Rule | Detail |
| --- | --- |
| Place | After the parameters and the result type. Repeat it to require every policy |
| Policy | A declared function, `name` or `alias.name`, returning `bool`. A parameter or local of that name is `KS_NAME`, anything else `KS_CALL`, another result `KS_SIGNATURE` |
| Arguments | Each policy parameter takes the guarded function's parameter of the same name. A missing one is `KS_SIGNATURE` |
| Refusal | Throws `Forbidden` with a fixed message. The body and the function's own `catch` and `finally` do not run. `kscript/routes` answers 403 |
| Route handler | Reads path segments only, never the query. A policy parameter is never the request body (`KS_ROUTE_PARAM`) |
| Refusal before 422 | On a route, a refused caller gets 403 even with a bad body, segment or missing record the policy does not read. A valid request asks once |
| [Component actions](#component-actions) | The guard holds for `Block.apply`, `Block.dispatch` and a direct call. Their input comes from the client, so an action's policy takes no parameters (`KS_SIGNATURE`) |
| Editor | `describe` lists a function's `guards`. Completion after `->can(` offers the `bool` functions whose parameters fit |
| Other blocks | A guarded handler on a non-route leaf never gives a policy a value from `param` (`KS_ROUTE_PARAM`) |
| Overrides | A composing type's own method replaces the composed one, guard included |
| Contracts | A bodyless method takes no guard (`KS_SYNTAX`). The struct that meets it guards its own method |

In a `policy` block, a method named `before` that returns `bool?` runs before every ability of the block: `true` allows, `false` refuses and `null` lets the ability decide. Its parameters are the first ones of each ability, such as the person, with the same names and types. A block with `before` has abilities and no `allowed`, which `before` would not be asked for. Anything else is `KS_SIGNATURE`. It holds for `->can`, a direct call of an ability and a resource route alike. Tests: `policy_block::before_decides_for_every_ability_unless_it_answers_null` and `before_is_refused_where_nothing_asks_it`.

```kscript
import "kscript/policy" as policy
struct User { admin: bool, name: string }
struct Post { owner: string }
policy Post {
    fn before(user: User): bool? => user.admin ? true : null
    fn edit(user: User, post: Post): bool => post.owner == user.name
}

echo Post.edit({admin: true, name: "Ann"}, {owner: "Bo"})
```

`policy Post(strict: true)` fails closed: a route whose function takes a `Post` needs one of its abilities, and so does one that takes any other type an ability of a strict policy takes, or it is `KS_POLICY`. One type is left out: the `auth.User` of `kscript/auth` that stands first in an ability, after the context. It is who acts, not what is acted on, so strict asks for nothing on a route whose function takes that user and no covered type. ⚠️ Strict does not check a create route, or any other whose ability takes only the user: guard it yourself. An `auth.User` in a later place, or another `User`, is covered. Test: `make_fields::a_strict_model_covers_its_routes_and_not_the_sign_in_pages`.

Take the person from a provider or another trusted source. A path segment is the client's choice. Arguments are evaluated by the caller before the policy runs. Keep policies free of effects. Check: `cargo test --locked --all-features --test it function_guards::`.

## Add-ons

A library wraps behaviour around functions. The add-on has an ordinary body and `next()` runs the function it wraps. A function takes it with `->name()` after its guards.

```kscript
export modifier retry<T>(times: int = 2) on fn(..): T {
    for i in 0..times {
        try { return next() } catch { echo "Trying again" }
    }
    return next()
}
```

```kscript fragment
import "./retry.kscript" { retry }
fn rates(day: string): string->retry(5) => load(day)
```

| Rule | Detail |
| --- | --- |
| Declaration | `modifier name<T>(a: int = 1) on fn(A, B): R` at top level, the argument list optional, with `export` or an `export { }` list, then `{ .. }` or `=> value`. `modifier` stays an ordinary name elsewhere |
| Target | `on fn(..)` fits any parameters, optional and named choices included. Otherwise the same number of required positional parameters, each of the same type. A type variable is bound by its first use |
| Result | A body must return the declared result, and must declare one (`KS_SIGNATURE`). With `: T` only what `next()` gave fits, so a fallback value, `any` or a generic record of `T` is `KS_TYPE`. A function without a result type gives `T` as `any` |
| `next()` | Runs the wrapped function with the caller's original arguments, any number of times. It takes no arguments and is not a value. It is called in the add-on's own body, not in a function, block or `parallel` (`KS_ADDON_NEXT`). A file with an add-on body cannot declare or import `next` (`KS_DUPLICATE`) |
| Arguments | `int`, `float`, `bool`, `string` or `duration`, with or without a default. At the `->` each is a literal or a file constant, by position, by name or as a `flag`. A computed value, a parameter, `null`, a hidden constant, a wrong type, or a flag that shares its name with anything in the file is `KS_ADDON_ARGUMENT`, checked while compiling. Inside the body they are read-only |
| Order | As written, the left one is outermost. `->can` comes first, and a guard after an add-on is `KS_SYNTAX`. Guards run once per call, and a refusal touches no add-on |
| Failures | An add-on can catch an ordinary failure of `next()`. `Forbidden` passes every `catch`, naming it is `KS_ADDON_NEXT`, and a `finally` still runs but cannot replace it or leave early. Fatal failures pass as everywhere |
| Name | Declared in the same file or listed by name in the import. Otherwise `KS_CALL`, or `KS_PRIVATE` for a private one |
| Listings | After a function's header, `->` completes the add-ons in the file or listed in its imports that fit it. `describe FILE` lists every add-on in `addOns` and, on each function of the application, their names in `fits`. `describe kscript/NAME` lists the exported ones. One without a body is never listed. A `- name: text` line in the doc comment documents an argument, and one that names none is `KS_DOC`. ⚠️ An add-on that keeps results is still listed for a function whose body reads the request or runs a `->can` further in, and is refused when it is used |
| Wrong target | `KS_ADDON_TARGET` at the `->`. Methods, block members, `fn` expressions and nested functions take none |
| No body | The add-on only declares. Using it is `KS_ADDON_PENDING` |
| Cost | Each use compiles its own copy, called directly. A call uses one frame for the function, one per add-on and one for the body, out of 1,000. At most 2,048 made functions 1 MiB of copied source and 1,048,576 forwarded arguments a program (`KS_LIMIT`) |

### Keep a result

`call.key` is a digest of the wrapped function and every argument of this call. `slot` keeps a result under it, in the process's memory.

```kscript
export modifier cache<T>(age: duration = 5m) on fn(..): T {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    let value = next()
    slot.put(call.key, value, age)
    return value
}
```

| Rule | Detail |
| --- | --- |
| Spelling | `call.key`, `slot.get(call.key)` and `slot.put(call.key, value, age)`, in the add-on's own body. Another key, method or use is `KS_ADDON_SLOT`. A body that uses `call` or `slot` cannot declare that name, nor can its file (`KS_DUPLICATE`) |
| Key | Covers the program's sources, the function and each argument with its type, so `1`, `"1"` and `1.0` differ. A default and the same value written out are one key. At most 4 MiB of arguments (`KS_VALUE_LIMIT`) |
| Slot | One for each use of an add-on. Two functions, packages or uses never share. Requests and workers of one process do. A restart, a dev reload or a new test starts empty |
| Kept | For 1 ms to 1 day (`KS_ADDON_SLOT` otherwise). `null` and results over 1 MiB are not kept. A slot holds 1,024 values and 4 MiB and drops its soonest to end. The process holds 64 MiB and then keeps nothing new |
| Read | `T?`. A value past its age, damaged or no longer of the declared type is `null` |
| Refused | At the `->` (`KS_ADDON_SLOT`): a hidden or function parameter, a hidden or function result, a result that is sealed or holds a sealed type at any depth, and a function that itself, or through what it calls, reads or answers the current request, or runs a `->can` or `->use` further in, on a function or a route. As it runs: a hidden value (`KS_HIDDEN`) or function (`KS_TYPE`) inside an argument or result |

The function's own guards run on every call, kept or not. Pass whatever decides the answer, such as the person or the tenant, as an argument ([security](security.md#kept-results)).

An add-on's body is checked where it is declared, used or not. It keeps its library's grants and the wrapped body keeps its own ([security](security.md#function-add-ons)).

#### Forget a kept result

`forget(rates)` drops every result that the add-ons of `rates` keep, so the next call works it out again. `forget(rates, "EUR")` drops the one for these arguments.

```kscript
modifier cache<T>(age: duration = 5m) on fn(..): T {
    let kept = slot.get(call.key)
    if kept != null { return kept }
    let value = next()
    slot.put(call.key, value, age)
    return value
}

fn rates(currency: string): int->cache(1h) => currency.length

echo rates("EUR")
forget(rates, "EUR")
forget(rates)
```

| Rule | Detail |
| --- | --- |
| Name | A function with an add-on, written as its name or `file.name`. Anything else is `KS_ADDON_SLOT` |
| Arguments | None, or one for every parameter |
| Reach | This process only. Other servers and workers keep theirs until the age runs out: keep a version in `kscript/shared` for those |
| A call in hand | One that already runs may keep what it worked out before |
| Your own `forget` | A function or binding of that name is called, and not this |

Not built: keys of your own, add-ons on methods, `->alias.name()`, and hover, definition and rename on an add-on's name ([design](../plans/plan-web.md#library-add-ons)). Check: `cargo test --locked --all-features --test it -- add_ons:: add_on_slots::`.

## Typed route literals

A route path can be written without quotes, with a type on every segment. The last item of a list is the handler and the items before it are guards.

```text
routes {
    get(/users/:user<int>, [signedIn, show])
    group(/teams/:team<Slug>) { get(/files/:path*<string>, files) }
}
```

| Rule | Detail |
| --- | --- |
| Where | The unnamed path of a selection block's child or group. Elsewhere it is `KS_SYNTAX` |
| Division and comments | A literal starts only with `/` straight after `(` or `,`. `a / b`, `a < b`, `//` and `/*` are unchanged, and `a<b>c` stays `KS_SYNTAX` |
| Segment | Fixed text, `:name<Type>` or `:name*<Type>` (rest of the path). A missing type or repeated name is `KS_ROUTE_PARAM` |
| Types | `int`, `float`, `bool`, `string`, a text type, a rule on one, or a model |
| Provided types | A type with `provide(request)` is `KS_ROUTE_PARAM`: its value would come from the provider, not the path |
| Parameters | A handler or guard parameter with the segment's name must have its type (`KS_ROUTE_PARAM` at the literal) |
| Bad input | A path that does not fit a typed segment is not that route: its guards do not run and the next route is asked, so `get(/shop/:code<int>, byCode)` can stand before `get("/shop/:name", byName)`. With no other route the answer is 404. The value is never echoed. A model segment needs a parameter, and an unknown record is that route's 404 |
| Guards of a skipped route | Skipped with it, a group's `use:` too. `05`, `+5` and `5%20` are no `int`, so a later `/admin/:page` answers `/admin/05` without the guard of `/admin/:code<int>` |
| Handler types | A handler's parameter type on a string path, such as `show(id: int)`, gives 404 and asks no other route |
| `[a, b, handler]` | The same as `->use(a)->use(b)`, ahead of the child's own modifiers. A refusal is 403. No block body, no empty list (`KS_SIGNATURE`) |
| Library | Needs the `param`, `pathParam` and, for a list, `guardUse` hooks. Trying the next route needs `fits`; without it a bad segment is refused by `reject`. `kscript/routes` has them |

String paths still work and are not type checked. The editor works inside a literal, using the same symbols as the code around it:

| In a literal | Behaviour |
| --- | --- |
| Completion | After `:` the route's handler and guard parameters, after `<` the segment types. Works on an unfinished segment |
| Go to definition and hover | A segment name goes to the handler's parameter (else a guard's), a type to its declaration |
| Rename | A segment, the parameters it fills and their `->can` policy parameters change together |
| Project | A package's route library is read only in a selected project. Without one, guard modifiers are not linked and handler names do not navigate |
| Pinned packages | A rename that would edit any file inside a pinned dependency is refused whole; unpinned `path` dependencies still rename |
| Rename refused | An imported handler, guard or policy reads the segment, no parameter reads it, or the new name repeats a segment. In a file with imports, rename needs a checked workspace, as elsewhere |

Not built: a literal `prefix:` in `bootstrap`, a typed `resource` path and named errors choosing a guard's status. Check: `cargo test --locked --all-features --test it -- route_literals:: lsp::`.

## Records: fields, defaults, methods and composition

`interface` is the one record keyword. It declares fields, optional fields (`note?: string`), defaults (`wheels: int = 4`) and methods. `this` is the receiver. The compiler also declares a constructor named like the type. The old spellings `type Name { … }` and `class Name { … }` report `KS_RENAMED` with the replacement `interface`. `type` now means only rules on one value (`type Pages with [int] { min: 1 }`). Records stay structural, so a literal that has the fields passes as the type and gains its methods.

```kscript
interface Vehicle {
    name: string
    wheels: int = 4
    note?: string
    fn describe(): string => "{this.name} on {this.wheels}"
}
let van = Vehicle(name: "van")
let literal: Vehicle = {name: "cart", wheels: 1}
echo van->describe()
echo literal->describe()
```

### A type's own method wins

A method of a type runs where a built-in or an imported function has the same name, also when the type comes from another file or a package (unreleased; up to 0.17.0 the built-in ran). Where the type of a value is not written, the call picks when it runs.

```kscript
struct Box {
    size: int
    fn get(key: string): string => 'own'
}
for value in [Box(size: 1), {size: 2}] {
    echo value->get('size')
}
```

This prints `own` and `2`.

A call picks only a method of a type that the calling file could write, and never one that needs a right: there it stops with `KS_UNTYPED_CALL`, so give the variable its type. A build without the host features has no rights to guard, so it never stops this way. A package cannot name a type of your application, so it gets the built-in, and private fields stay hidden from it.

| The value | What runs |
| --- | --- |
| Written as the type, imported here | The type's method |
| Of no written type, or of a type that this file does not import | The method of the struct it is, when this file could write the type, else the built-in |
| Its type is not exported, seen from another file | The built-in |
| The arguments do not fit the method by their written types, or it no longer passes its type | The built-in |
| Its own method needs a right (files, network, a service), and this file could write the type | `KS_UNTYPED_CALL` |
| `->type()` and `any->toJson()` | The built-in |

In such a call, an argument that calls something takes no type from the parameter, so it runs the same whichever method is picked.

Calls of this kind among each other's arguments multiply what is built, so a deep nest stops with `KS_LIMIT` at the call: past eight nested where one type has the method, four where three do. Give the value a type, or put the inner result in a variable first.

The method gives its own type, which need not be the built-in's. Where the result goes straight into a written type that it does not fit, the `KS_TYPE` failure names the method that ran, such as `Box.get`.

`check` warns at a method that needs a right and has the name of a built-in of a map, such as `get` or `set`.

A value stays a struct for these calls only where the code made it one:

| Change | Still a struct |
| --- | --- |
| `box.size = 9`, `->set` of its own field, `->merge` of its own fields, `->remove` | Yes, while every field still passes. Else the built-in runs |
| `->set` or `->merge` that adds a field | No, a plain map |
| JSON, a cache, a queue or a session and back | No, until a written type reads it |
| A plain map with the same fields | No, never |

Nothing else shows the difference: `==`, `.keys()`, `.length`, `echo` and `toJson` see the same fields.

Check: `cargo test --locked --features host --test it -- method_wins:: pick_rights::`.

### Lists and maps that start empty

```kscript
struct Board {
    title: string
    todos: list<string> = []
    settings: map = {}
}
fn names(only: list<string> = []): int => only.length

echo Board(title: "Home")->toJson()
echo names()
```

This prints `{"settings":{},"title":"Home","todos":[]}` and `0`. Each value has a list of its own.

| Rule | Detail |
| --- | --- |
| Where | A field of a struct or a component, and a parameter of a function, also an optional or hidden one |
| `any` | Takes both |
| `[]` for a map, `{}` for a list or a struct | `KS_TYPE` |
| `[1]` or `{a: 1}` | Built again [each time it is needed](#defaults-that-run) |
| A column of a model, an argument of an add-on, a query value of a route | Not taken |

Check: `cargo test --locked --test it empty_defaults::`, and `live_components::a_component_starts_with_the_entries` for a component.

A record in a component's default takes its own [defaults](#literals-take-defaults), in any order of the file.

| Default | Result |
| --- | --- |
| Leads back to itself, such as `next: Board? = {title: "a"}` in `Board` with another such field left out | `KS_DEFAULT`, also where nothing uses it. Write the field: `{title: "a", next: null}` |
| Too deep or too often: 64 defaults inside one another, more than 96 expressions deep through them, or more than 10,000 defaults that fill others in turn | `KS_LIMIT` |

Check: `cargo test --locked --features host --test it -- live_components::a_default live_components::defaults_that`.

#### Defaults that run

A default of a parameter can be any value that the file can build: a list, a map, a constant, a struct, an `if`, a call. A default of a field is made of constants.

```kscript
const pageSize = 20

struct Point { x: int, y: int }
struct Search {
    text: string
    size: int = pageSize * 2
    tags: list<string> = ["new"]
    from: Point = Point(x: 0, y: 1)
}
fn shown(search: Search = Search(text: "all")): string => "{search.text} {search.size}"

echo shown()                                   // all 40
echo Search(text: "x", tags: []).from.y        // 1

fn area(width: int, height: int = width): int => width * height
echo area(3)                                   // 9
```

| Rule | Detail |
| --- | --- |
| When | Each time the argument or field is left out, so nobody shares its value. A plain literal costs nothing extra |
| Which names | Those of the file that wrote it, also when another file composes the struct |
| A parameter before it | May be read. One that comes later, `this`, `throw` and `return` are `KS_DEFAULT` |
| A field of a struct | Constants only: a value, a list, a map or a struct made of constants. A call or another field is `KS_DEFAULT`, so data from outside never runs code |
| A file, the network, the terminal or a service, also through a function | `KS_DEFAULT`. The clock and random values are allowed |
| A default that needs itself, as in `struct Node { next: Node = Node() }` | `KS_CYCLE` |
| Two composed structs with such a default for one field | `KS_DUPLICATE`. Give the struct its own field |
| JSON, a form or other data | Never filled, as with every default |
| A field of a model or a component, an argument of an add-on, a function with type variables | A constant only |

Check: `cargo test --locked --test it computed_defaults::`.

### Declared fields only

A value checked against an interface is a copy holding only its declared fields. Anything else is dropped (a key written in a literal is refused instead, below), so `toJson`, `echo`, state and SQL never see it.

```kscript
interface Pub { name: string }
interface User { name: string, password: string }
let user: User = {name: 'ann', password: 'pw'}
let shown: Pub = user
echo shown->toJson()                              // {"name":"ann"}
let parsed: Pub = '{"name":"b","admin":true}'->parseJson()
echo parsed->toJson()                             // {"name":"b"}
```

| Case | Result |
| --- | --- |
| Typed `let`, `var`, parameter, function or route result, `list<T>` item, nested field, library `Self` result | Extra keys dropped |
| The source value | Unchanged: `user` still has `password` |
| A library `Self` result that breaks the record | Fails in a script's own call. `catch Type` on a typed binding catches it when the call is written in the bound expression, not inside a function it calls. A bound route parameter rejects instead. A record with another library's sealed field cannot pass |
| A library `list<Self>` result | Each row is checked as the record, so `for book in rows` has the model's type |
| A narrowed value checked as the wider type again | `KS_FIELD`, since the field is gone |
| Untyped `parseJson`, `map`, `any`, or the result of `set`, `merge` and `push` | Keeps every key until checked |
| Unknown keys in JSON | Dropped. A [JSON mapping](#json-mappings) can reject them (`strict`) or keep them (`...field`) |

A missing or wrong declared field still fails. The [tests](../tests/declared_fields.rs) run on the VM and standalone.

#### Literals are strict

A map literal written where an interface is expected must use only its fields. An unknown key is `KS_FIELD` at the key, and a near miss (one letter added, dropped, changed or swapped with its neighbour) carries a `fix` the editor applies.

```text
interface User { name: string, active?: bool }
let u: User = {name: 'ann', actve: false}    // KS_FIELD. Did you mean active?
```

| Literal | Checked |
| --- | --- |
| Binding, assignment, argument, result, nested field, `list<T>` item | Yes |
| `?:` branches, `match` arms and the `??` fallback of such a position | Yes |
| Bound to an untyped name first, then used as the type | No. It narrows, as above |
| Built at run time: `parseJson`, `merge`, `set`, a `map` value | No. It narrows |

To drop keys on purpose, bind the wider value first. A literal in a list, branch or arm must also have every required field, which was a run-time `KS_FIELD` before. An empty `{}` there is still [checked when it is reached](#literals-take-defaults). Check: `cargo test --locked --test it records::`.

#### Literals take defaults

A literal may leave out a field that has a default, wherever it is checked above.

```kscript
struct Recipe {
    title: string
    likes: int = 0
}
let recipe: Recipe = {title: "Pancakes"}
echo recipe->toJson()
```

This prints `{"likes":0,"title":"Pancakes"}`.

| Left out | Result |
| --- | --- |
| A field with a default, in a `struct`, component or model | The default, as the declaring file means it. An optional field (`note?: string = "none"`) takes it too |
| A field a component or model gets from `with [...]` | The default of the struct that gives it. `KS_FIELD` when two unrelated structs give the field: write it |
| A field with a default in a struct with [`requires`](#composition-with-with-a-b) | `KS_FIELD`. Such a struct is only a part of others and has no constructor, so its defaults are not used |
| A field of an item added on its own line: `cards->push({title: "a"})`, `prepend`, `insert`, `replaceAt` | The same, as the list is stored again. With the result used elsewhere, the item is plain data |
| A required field without one | `KS_FIELD` |
| Every field: `let book: Book = found.row ?? {}`, where `found.row` is `any` | The defaults, when every required field has one. Otherwise `KS_FIELD` when the `{}` is reached, so this line reads "the record, or fail". The same in a ternary, a `match`, a list, or a `hidden` or `private` field. After a `Book?`, or where `{}` is the whole value or another field of it, `KS_FIELD` is at compile time |
| A label such as `kind: "cat"` | `KS_FIELD`. It says which struct this is, so write it. In a union it picks the struct whose defaults are used, as text or a constant. A label computed at run time picks none |
| A `private` or `private set` field with a default | The default in the declaring file, for a literal that is the whole value or a field of one. Elsewhere (another file, a list, a branch, a `catch`, a `hidden` field) `KS_FIELD`, or absent when the field is optional: call the constructor |
| A field of a literal before or after `catch` | The same. A literal with a missing or misspelt field is `KS_FIELD` at compile time, not caught. An empty `{}` before `catch` is checked when it runs, so the handler can catch it |
| Any field of parsed data, a bound map or `merge` | `KS_FIELD` when required. Data is never filled |
| A field an `action` or `Self.Partial` does not name | Unchanged. These name only what changes. A struct literal inside a changed field is filled |

Check: `cargo test --locked --test it literal_defaults::`.

An exported record with methods or defaults also exports its constructor. A plain exported data shape exports only its type. Every `catch` level works in a record: a handler after the closing brace, a handler after a method, and `catch` on a function, block, expression, lambda or typed boundary.

### `struct`, the second spelling

`struct` declares exactly what `interface` declares today, with the same fields, defaults, methods, `with` list and rules, and both can sit in one module graph. A value of one is accepted where the other is named. `interface` stays valid for a record because the libraries still use it; the plan retires it only after the catalogue moves.

### Behaviour contracts

`interface` with only bodyless methods is a contract. A struct meets it by having the same methods, so a real store and a fake meet one contract with no declaration naming it.

```kscript
interface Store {
    fn read(key: string): string
}
struct Real {
    prefix: string
    fn read(key: string): string => "{this.prefix}{key}"
}
struct Fake {
    fn read(key: string): string => "fake {key}"
}
fn show(store: Store): string => store->read("a")
echo show(Real(prefix: "real:"))
echo show(Fake())
```

| Rule | Detail |
| --- | --- |
| Declaring | Only `fn name(a: T): R` lines, no bodies, fields, defaults, `with` or `requires`. A contract has no constructor. `struct` with a bodyless method is `KS_SYNTAX`. |
| Meeting | Where a struct value reaches a slot typed as the contract (argument, `let`, field, result, assignment): every contract method must be visible on the struct, composed ones included, with the same parameter names in order, the same parameter types, all required, and an assignable result (`R`, or `R?` in the contract). Anything else is `KS_CONTRACT` at the use, with `related` pointing at the contract line and `requirement` naming the method. ⚠️ A contract method with no result type is met only by a method that returns no value (`=> put(n)` counts when `put` is a function of the same module that returns none), so `item->log(1)` can stand alone on a line |
| Held value | A dispatch table of function values that call the struct's own methods, the same checked calls as a direct call. The table has only the contract's methods: `->other()` is `KS_METHOD`, there is no field access and no `toJson`. The struct is not exposed or serialized |
| A method a struct may leave out | `fn label?(): string` in the contract. A call through the contract answers `string?`, null when the struct has no such method: `s->label() ?? "shape"` |
| Not accepted | A map, `any`, `null` for a non-null slot, or a nullable struct (`KS_TYPE`, `KS_FIELD` or `KS_NULLABLE`). Another list does not turn into a list of a contract (`KS_CONTRACT`) |
| [Lists](#behaviour-contracts) | `let all: list<Store> = [Real(prefix: "r:"), Fake()]` holds different structs. Add with `->push` or `->prepend`, and write by index. `for`, `all[i]`, `->filter` and `->sortBy` keep the contract; `->first()` and `->last()` do not yet. `->insert` and `->replaceAt` are `KS_CONTRACT` |
| Bounds | `fn name<T: Contract>(item: T)` binds the same way. A result of `T` is the contract |
| Imports | A contract and a struct may come from different modules. Methods follow the visibility they have to a direct call |
| Grants | Dispatch adds no rights. The table is made in the calling module, and a library that calls it needs the [function value delegations](#function-values-and-callbacks) |
| Editor | `item->` offers only the contract's methods |

Tests: `contract` in `tests/records.rs`, `tests/generics.rs` and `tests/completion.rs`, and `app_file_grants`. Not built: optional or defaulted contract parameters, a contract inside `map<…>`, a contract composed with `with`.

### Composition with `with [A, B]`

`interface User with [Authable] { name: string }` composes the interfaces in the list, the same `with [...]` as `type X with [string]`. Each must be an exported interface in a direct import, or a local one. The composing type gets their fields, so a literal needs them (`KS_FIELD` when missing). It also gets their methods: `user->verify(pw)` calls the method declared by `Authable`. Everything is resolved while compiling, so no method appears at run time unless the declaration names its interface.

The composing constructor keeps every composed default. A default is resolved where its interface declares it, so a constant or enum member there never picks up a same-named one in the composing module. A default the declaring module cannot resolve is `KS_DEFAULT`. They fill a [literal](#literals-take-defaults) too. When composed interfaces give one field different defaults it is `KS_DUPLICATE`, unless the type declares the field itself or one interface composes the other, whose default it then overrides. A field one interface requires and an unrelated one defaults stays required, whatever order `with` lists them; the composing one wins over the composed. Check: `cargo test --locked --test it records::`.

A composed method may name what it needs from its receiver with `requires`. A requirement adds no field and no constructor parameter. The composing type must have a field of that name and exactly that type, its own or composed. Otherwise `KS_FIELD` lands on the composing declaration, with `related` giving the requirement's span, `relatedFile` its file and `requirement` its name. A record with a requirement has no constructor, so it cannot be built alone. A composing type that declares its own `requires` is checked against itself, so the requirement must be met by its own or its composed fields (`KS_FIELD` otherwise, so it fails closed). Reading a host field without `requires` still works. Not built: `requires fn …` for methods.

```kscript
struct Label {
    requires title: string
    fn label(): string => this.title
}
struct Ticket with [Label] { title: string }
echo Ticket(title: "hi")->label()
```

```kscript
interface Authable {
    passwordHash: string
    fn verify(pw: string): bool => this.passwordHash == pw
}
interface User with [Authable] {
    name: string
}
let user: User = {name: "ann", passwordHash: "x"}
echo user->verify("x")
```

| Rule | Detail |
| --- | --- |
| Conflicts | A field in two interfaces with different types, or a method in two interfaces the type does not define itself, is `KS_DUPLICATE` at the declaration. An own method wins |
| `this` | In a composed method, `this` has the **composing** type, so `this.name` reads a field only `User` has. The compiler compiles one copy per composing type, and names in the body resolve in the interface's own module. A method that needs such a field is callable on the composing type only, not on a value typed as the bare interface (`KS_METHOD`) |
| Constructor | A composed type gets one: its own fields first, then the composed ones. `User(name: "ann")`. Composed defaults are resolved in the declaring module. Every exported composed type exports its constructor, whether or not it has defaults, because the parser cannot see composed defaults across modules |
| Models | `model User(table: "users") with [Authable] { name: string }` makes the composed fields columns through the library's typed `field` hook, after the model's own. A column the model declares itself must match the composed type (`KS_DUPLICATE`). A composed default reaches `field` as the model's own does, and a field two structs give reaches it once |
| Limits | At most 8 names in a list and 32 interfaces after nesting. A cycle is `KS_TYPE` |

## Library block features

Libraries build routes, environments, models and queries from [typed blocks](#typed-blocks-from-libraries). The compiler adds hooks, never route or model keywords. All rows are implemented on `host` builds unless marked.

| Feature | State | Rules in |
| --- | --- | --- |
| F1 children on named builders | ✅ | [blocks with children](#blocks-with-children) |
| F3 handler result by static type, F4 typed handler parameters, F9 `fail` hook, F22 handlers by kind | ✅ | [typed handler parameters](#typed-handler-parameters), [handlers by kind](#handlers-by-kind) |
| F5 lazy guards (function values) | ✅ `kscript/routes` 0.3.0 | [function values](#function-values-and-callbacks) |
| F6 catchable typed boundary | ✅ | [catchable typed boundary](#catchable-typed-boundary) |
| F7 block-declared types | ✅ | [block-declared types](#block-declared-types) |
| F8 query fields | ✅ C, D, G. ❌ E | [query fields](#query-fields) |
| F12 named routes | ✅ | [named children](#named-children-and-a-program-index) |
| F13 deploy inside the environment block | ✅ | [packages](packages.md#named-run-environments) |
| F14 live components, F16 policies | ✅ | [packages](packages.md) |
| F17, F23 bootstrap and project folders | ✅ | [bootstrap](#bootstrap-and-project-folders) |
| F19 doc comments and attributes | ✅ | [doc comments](#doc-comments-and-attributes) |
| F20 records, composition, generics | ✅ `interface`, `with [..]`, `list<T>`, generic functions. ❌ generic interfaces, `map<K, V>`, `is`, derived types | [records](#records-fields-defaults-methods-and-composition) |
| F21 value rules and flags | ✅ trim/lower/upper, flags, `pattern` | [value rules](#value-rules-and-flags) |

### Bootstrap and project folders

`bootstrap { … }` in the entry lists the files that make up the project.

```kscript fragment
// main.kscript
fn apiAuth(ctx: routes.Context): bool => …

bootstrap {
    routes("routes/web.kscript")
    routes("routes/api.kscript", prefix: "/api", use: apiAuth)
    policies("app/policies.kscript")
}
```

| Rule | Behaviour |
| --- | --- |
| Entry | `kscript.json` `"main"`, else `main.kscript`. `app.kscript`, `index.kscript` and `web.kscript` give `KS_ENTRY` with a rename hint. `"app": {"main": …}`, as C# projects write it, gives `KS_RENAMED` |
| Block | One top-level `bootstrap { }` without arguments. `bootstrap` is not a keyword: an import with that name keeps its meaning |
| Listing | Literal project-relative `.kscript` paths, resolved like `./` imports. `..`, absolute paths, links, missing files, test modules and repeats are errors (`KS_IMPORT_PATH`, `KS_TEST_ONLY`, `KS_DUPLICATE_IMPORT`, `KS_BOOTSTRAP`). No globbing |
| Route files | Imports, functions, types and exactly one `routes { }` block. Importing one elsewhere is `KS_MODULE_BODY` |
| Joining | The loader moves every file's routes into one program `routes` block in listed order, each as `group(prefix, guards…)`. Names are program-wide (`KS_DUPLICATE` on repeats) |
| Guard scope | `use:`, `prefix:`, `to:` and `after:` cover only the routes in their own file. `bootstrap(use: guard, after: f) { }` covers all listed files |
| Grants | The application's own files share its rights, whether listed or imported; packages do not ([which files](security.md#which-files-are-the-application)). A `policies` file or import may not import a listed routes file (`KS_BOOTSTRAP`) |
| Folders | A library's `kscript.json` lists `"folders": ["jobs"]`. `bootstrap { jobs("jobs/send.kscript") }` or the default `jobs/` folder loads `.kscript` files in name order, at most 256, one top-level block each. `"paths": {"jobs": "…"}` moves a folder. A library may name one inside another, `"database/migrations"`: its last part is the name in `paths`. `routes`, `policies`, `bootstrap`, `tests`, `src` and `libraries` are reserved (`KS_MANIFEST`). Unknown or linked folders are `KS_FOLDER` |
| Lock | Files are hidden imports of the entry (`#app0`, `#listed:<name>:<i>`, `#folder:<name>:<i>`) |
| Builds | `host` builds only. The production CLI has no `serve` or `deploy` and runs standalone programs |

Tests: [`app_bootstrap.rs`](../tests/app_bootstrap.rs), [`bootstrap_folders.rs`](../tests/bootstrap_folders.rs), [`handler_injection.rs`](../tests/handler_injection.rs).

### Query fields

A library names the model's fields with receiver-bound forms. They are a closed set, not generics. Only exports whose first parameter is `self` may use them.

| Form | Meaning |
| --- | --- |
| `values: Self` | One whole record, or every field of the model by name |
| `values: Self.New` | One whole record without [what the library fills in](#a-record-before-it-is-saved), such as an ID the database numbers |
| `test: Self.Filter` | [A condition over the fields](#conditions), `.pages > 300 and .title->startsWith("The")` |
| `values: Self.Partial` | Some of the model's fields, at least one, by name or as one record. `null` means `IS NULL`. Lists are not supported yet |
| `column: Self.Field` | One field word, `.title` or a bare `title`. A local binding wins over a bare word |
| `relations: list<Self.Path>` | [Relations of relations](#paths-of-relations), `[.books, .books.notes]`. `Self.Path` takes one |
| A result `Self`, `Self?`, `list<Self>` | The model whose block value starts the chain. Results are checked data, each row of a list too |
| A result `Paged<Self>` | A [generic record](#generic-records) of the caller's records. `Pair<Self, int>` and `Paged<Self>?` work too |

`values` of `add` below is a `Self`, and `changes` of `update` a `Self.Partial`.

```kscript fragment
Note->add(id: 7, title: "Milk")          // fields by name
Note->add({id: 7, title: "Milk"})        // the same, as one record
Note->add(note)                          // a Note, or any value checked as one
Note->update(7, {title: "Bread"})        // some fields
let recent = Book->where(owner: user)->sortBy(.title)->take(10)->rows()
let novels = Book->where(.pages > 300 and .genre == novel)->rows()
```

| One record | Rule |
| --- | --- |
| Where | In the parameter's own place, or under its name: `add(values: note)`. It is always the whole record, never one field of it. A record and named fields in one call are `KS_ARGUMENT` at the first named field, and so are two records |
| Written `{...}` | The same as named fields: every field, defaults filled, each value checked while compiling. Also in a ternary, a `match` or after `??`. An unknown key is `KS_FIELD` with a suggestion, a repeated one `KS_DUPLICATE` |
| A typed value | Checked while compiling as any [struct value](#declared-fields-only). Extra fields are dropped |
| Data (`map`, `any`, parsed JSON) | Checked when the call runs. Extra fields are dropped and defaults never fill it, so a missing field is `KS_FIELD`. ⚠️ A person who writes the JSON sets every field, `role` included. Name the fields, or check the data as a struct of the public ones first |
| `null`, a number, a list, text | `KS_TYPE`. A `Note?` is `KS_NULLABLE`: unwrap it first |
| `hidden` field | The library receives it still hidden. `Self.Partial` takes the plain value. ⚠️ `kscript/job` refuses such a job at dispatch, and `kscript/mail` stops with `KS_HIDDEN` when a template prints the field |
| `private` or `private set` field | A literal sets it only in the file that declares it. In data it is `KS_PRIVATE`. So is another struct's value, in every file: only the model's own value carries it. ⚠️ Arguments given by name do not check this yet |
| Relation | Not part of the record. Leaving it out is fine and naming it is `KS_ARGUMENT`. Only a relation given by name to `Self.Partial` reaches the library, which decides. A value's loaded relations are removed. A `Self` result or a method's `item: Self` may lack it too, and nothing else may: a request body or parsed text without one is refused. Reading `.posts` when it is not there fails (`KS_KEY`). `->get("posts")` gives `null` |

| `Self.Partial` | Rule |
| --- | --- |
| A literal | Any of the model's fields, no defaults |
| A literal in a ternary, a `match` or after `??` | `KS_TYPE`. Type it first: `let edit: Edit = done ? {title: "x"} : {age: 4}` |
| A struct | Every field must be one of the model's (`KS_FIELD`) and of its type. A field it does not hold is left out and a `null` is kept. ⚠️ A constructor call such as `Filter()` holds `null` for an optional field left out. A literal `{}` does not |
| Data (`map`, `any`) | `KS_TYPE`: it could name any field. Check it as a struct first |
| Nothing named | `KS_MISSING` for a required parameter, `null` for `values?: Self.Partial` |

| Checked | Rule |
| --- | --- |
| When | Every rule runs before the library's code: field rules, then [`rule` lines](#cross-field-rules) and [`rule match`](#required-fields-by-case) |
| Some fields | A rule between fields runs only when the call names every field it reads. The compiler cannot see the stored `starts` of `update(4, ends: 2)`, so a library that stores records asks for the [`rules`](#library-defined-contracts) and checks them there. `kscript/orm` does |
| A query | `where(starts: 5, ends: 2)` breaks `starts < ends`, so it stops too: no row can match |
| A failure | Stops the program, unless [a `catch` follows](#catchable-typed-boundary) |

| Every field (`Self`), by name or as `{...}` | Rule |
| --- | --- |
| Left out | Its [default](#literals-take-defaults) is written into the map, one from `with [..]` too. Without one, `KS_FIELD` at the call, also for a nullable field. With every field defaulted the call needs none |
| `null` | Only for a `T?` field |
| Optional | `values?: Self`, `Self?` and a choice are `KS_TYPE` in the library |

| `Paged<Self>` | Rule |
| --- | --- |
| At the call | `Book->paginate()` is an `orm.Paged<Book>`, checked as one. Its records may lack their relations, as any `Self` result. It is as [exposed](#exposed-models) as `Book` |
| In the library | A `Paged<map>` |
| Refused | `KS_TYPE` for a parameter `Paged<Self>`, for `Self?`, `Self.Partial`, `Self.Field` or `list<Self>` as the argument, and for `list<Paged<Self>>` |

An unknown named field is `KS_LABEL`, beside a record too, an unknown `.word` is `KS_ENUM`, a wrong value is `KS_TYPE`. Values are always bound parameters and columns are `Field` enum members, never text. Completion offers the fields inside `add({` and `sortBy(.`. Tests: [`queries.rs`](../tests/queries.rs), [`model_records.rs`](../tests/model_records.rs), [`model_paths.rs`](../tests/model_paths.rs) and [`model_filters.rs`](../tests/model_filters.rs).

#### Conditions

`where(.pages > 300 and .genre == novel)` above is a condition. Others are `.sold or not (.title->contains("sea", ignoreCase))` and `.author_id in [ada.id, eve.id]`.

| Piece | Rule |
| --- | --- |
| Tests | `== != < <= > >=`, `in`, `not in` with the field on the left, `->startsWith(x)`, `->endsWith(x)`, `->contains(x)`. A `bool` field is a test by itself. Join them with `and`, `or`, `not` and brackets |
| Value | Any expression of the field's type. For an order it may lie outside the field's own rules, as in `.id > 0`. `== null` and `!= null` work on every field |
| A second field | `.sold > .stock`. Both hold the same kind of value, and IDs the same model. Not money, hidden, a list or a map. Needs a `kscript/orm` that knows `other` |
| `ignoreCase` | After the text, or `ignoreCase: flag` |
| The library gets | Plain data, never the text: `{all: [..]}`, `{any: [..]}`, `{not: node}`, `{field, op, value}` and `{field, op, other}`. `op` is `eq ne lt le gt ge in startsWith endsWith contains`. `fold: bool` is there when the call names `ignoreCase` |
| With named fields | `where(self, values?: Self.Partial, test?: Self.Filter)` takes one of the two. Both are `KS_ARGUMENT`, neither is `KS_MISSING` |
| Refused | An unknown field is `KS_ENUM`, a wrong value or an operator the type does not have `KS_TYPE`, a relation `KS_RELATION`, another file's `private` field `KS_PRIVATE`, a field compared with itself `KS_ARGUMENT` |
| `hidden` field | Only `==` and `!=`, with a plain value |
| Limits | 8 levels and 64 tests (`KS_LIMIT`) |
| Data from outside | Cannot be a condition. Write the test and put the data in as its value |

#### A record before it is saved

A library names the types it fills in with `export enum Filled { Id }`. `Self.New` is then the record without the fields of those types.

| Piece | Rule |
| --- | --- |
| By name, or as `{...}` | Naming such a field is `KS_ARGUMENT`. The other fields follow the rules of `Self`: every one, defaults filled |
| A typed value or data | The field is taken out before the library sees the record, so a sender cannot choose an ID |
| A struct that lacks fields | `Book->create(input)`: a field that `input` lacks, or left out as an optional one, gets its default, or `null` where it may be null. With neither it is `KS_FIELD` at the call. A `map` is data: what it lacks shows when it runs |
| Rules between fields | One that reads such a field does not run yet |
| In the library | `KS_TYPE` without the enum, or when it names a type the library does not export. `Self.New` and `Self.Filter` are parameters only |

#### Paths of relations

`Author->with([.books, .books.notes])` asks for each author's books and the notes of each book.

| Piece | Rule |
| --- | --- |
| First word | A [relation](#model-ids-and-relations) of the model |
| Each next word | A relation of the model the word before leads to. Its file needs no import |
| The library gets | A list of steps for each path, `{name, relation}`. `relation` is what that field's own model was told: `kind`, `by`, `model` and so on, with the model's own relations as `model: null` |
| Refused | An unknown word is `KS_ENUM`, a field that is no relation `KS_RELATION`, both at the word. More than 8 words are `KS_LIMIT`. A variable is `KS_ARGUMENT`: paths are written in place |
| `list<Self.Field>` | Takes one level. `.books.notes` is `KS_RELATION` at `notes` |

### Value rules and flags

| Piece | Behaviour |
| --- | --- |
| `trim`, `lower`, `upper` | Rules on `type … with [string]` |
| `pattern: /…/` | A [regular expression](native-types.md#regular-expressions) that the whole text must match |
| Field flags | `username: Username(unique)`. Each flag is an optional `bool` member of the library's `FieldType`. Unknown flag `KS_ARGUMENT`, repeat `KS_DUPLICATE` |
| What the field is | `FieldType` may also declare `references?` (`{table, key}` of the model whose ID the field holds) and `filled?: bool` (its type is one [the library fills in](#a-record-before-it-is-saved)) |
| Rule data | `FieldType.rule` carries `[min, max, oneOf, fold, pattern, ...]` for `CHECK`. A pattern with flags is written `/…/i`. A slash in a pattern is `\/`, so a first `/` always means that form |
| Errors | A duplicate on a non-key `unique` field is 422 `{path, code: "unique"}`. A duplicate key is 409. The storage service never reports SQL text |

## Other proposals to prototype

Use records or structs with methods and composition. Resolve compatibility with existing `type`, joined types, factories and `extend` before introducing `struct` or `impl`. Evaluate static failure annotations such as `T!` separately. Test cleanup on error, return and cancellation. Keep dynamic input possible with explicit checks at typed boundaries.

## Typed blocks from libraries

A direct import can expose a block by exporting an ordinary function named `block`. For example, save this file as `badge.kscript`.

```kscript
export interface Badge { title: string, visible: bool }

export fn block(title: string, visible: bool = true): Badge {
    return {title: title, visible: visible}
}
```

Save this caller beside it as `main.kscript` and run `kscript main.kscript`. It prints `Ready`.

```kscript fragment
import "./badge.kscript" as tag

let badge = tag {
    title: "Ready",
    visible: true
}
if badge.visible => echo badge.title
echo badge == tag.block(title: "Ready")
```

The parser translates `tag { title: "Ready" }` to `tag.block(title: "Ready")`. The alias determines which direct import supplies the function. Renaming the alias changes the spelling of the block. The same rule lets [the providers library](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-providers) offer `environment { name: "stage", kind: "site", port: 9090 }` when imported as `environment`. Both `environment` and `block` remain ordinary identifiers.

- Put the opening brace on the same line as the alias. Supply at least one `label: expression` field. Separate fields with commas. A trailing comma is allowed. Use explicit values for flags, including `visible: false`.
- The first field distinguishes a call from a statement body. `if ready {}`, `while ready {}` and `for item in items {}` keep their meaning. For a function requiring no arguments, use `tag.block()`.
- Fields evaluate once in source order. The [ordinary call rules](#calls-are-a-language-feature) check names, types, defaults and alternatives. A field can take a nested block or a typed interface. Checking or formatting the caller never runs the library. Locks, visibility and host grants apply exactly as for the qualified call.
- The explicit call with named arguments stays valid.

The [block tests](../tests/typed_blocks.rs) cover both execution paths, invalid fields, editor suggestions and denied host access.

### Blocks with children

A library can export an interface and a `block` function returning it. The arguments in parentheses initialise the block. Each child must be an exported function from that library whose first required parameter is `self` of the same interface type and whose result is also that type. The compiler supplies `self` and checks the remaining arguments as ordinary calls. The words `routes`, `environment` and `get` have no special meaning outside their imports.

For example, after adding `kscript/providers`, use this setup in a development script. Each call receives the preceding result. The block returns the final setup.

```kscript
import "kscript/providers" as environment

let site = environment(name: "staging", kind: site) {
    run(entry: "web.kscript", port: 8081)
    check(path: "/up", every: 60)
}
echo site.port == 8081 and site.health.every == 60
```

For a selection block such as [routes](packages.md#text-routes), the library also exports three functions. Given a state type `S`, a handler value type `V` and a result type `R`, their signatures are `matches(self: S): bool`, `handle(self: S, value: V): R` and `finish(self: S): R`. A library can add an optional `handleText(self: S, value: string): R` beside `handle`. The compiler then picks one hook for each handler from its static result: text (`string`, a refinement of it or a native text type such as `email`) binds `handleText`, anything else is checked against `V` and binds `handle`. A handler cannot mix the two, whichever return comes first, and a nullable or union result is never text. Without `handleText` every handler binds `handle`, exactly as before. These hook names and `block` are reserved for the protocol within this scope.

The compiler calls each child in order and tests its returned state with `matches`. On the first match it executes that handler body and passes its return value to `handle`. A handler's `return` leaves only that handler. Later children and their arguments are skipped. If no child matches, `finish` receives the last state. Handlers can use enclosing locals. The compiler emits direct calls and branches for both backends. See [the scoped call tests](../tests/typed_blocks.rs).

A selection library can also export `fail(self: S, err: map): R`, with the same `R` as `handle`. A catchable failure that escapes the selected handler then goes to `fail` instead of leaving the block. `err` is the value `catch as err` would bind, so `?? throw NotFound "No book"` reaches `fail` with `err.type == "NotFound"`. The compiler also sets its entry `#answer`: `{status, exposed}` of a [declared error](#typed-payloads) that names a status, and `null` for anything else, whatever the failure claimed. A guard of `->use`, `->can` or a group that throws goes to `fail` in the same way, and neither the handler nor a later guard runs. A `catch` inside the handler runs first. [Fatal failures](#fatal-failures) never reach `fail`, and a failure raised by `fail` itself leaves the block. A wrong signature reports `KS_SIGNATURE` at the first handler. The `fail` tests in [typed blocks](../tests/typed_blocks.rs) cover both backends. This is the F9 experiment of elegant blocks.

### Library-defined contracts

A block library describes its grammar with exported KScript functions. The compiler reads the signatures without executing the library. The [schema example](../examples/blocks/main.kscript) imports a [local module](../examples/blocks/model.kscript). Run it with `kscript examples/blocks/main.kscript`.

```kscript fragment
import "./model.kscript" as model

model User(with: SoftDelete) {
    username: handle,
    password: Password,

    fn primaryKey() => "username"
    fn onLazyLoad() {
        echo "User schema ready"
    }
}

echo User.columns["username"]
```

A library opts into names through the first parameter of `block`. A required `name: string` requires a name. A default such as `name: string = "Anon"` also allows anonymous calls. Without that parameter the block is anonymous, so `routes api(middleware) { ... }` is rejected. The name supplies the first argument and binds the completed value as a local constant. An explicit argument such as `environment(name: "staging")` also supplies the name without introducing a binding. Both `model User` and `model user` are valid. The remaining arguments follow ordinary rules for flags, defaults, named alternatives, enums and [refined values](native-types.md). Local bindings take precedence over bare enum words.

For a block returning an exported interface `S`, the library controls the available members.

| Export | Meaning inside the block |
| --- | --- |
| `field(self: S, name: string, typeName: Kind): S` | Accept a field such as `username: handle`. Use an enum for either argument to restrict the names or type spellings. Use `string` for an open set. |
| `field(self: S, name: string, type: FieldType): S` | Accept typed fields such as `title: Title`, `owner: string?` or `days: int = 0`, and declare a record type. See [block-declared types](#block-declared-types). |
| `member(self: S, name: string): S` | **Experiment (F16 B), `host` builds.** Accept any `fn` child as a member, an open method set. The compiler lifts each method to the exported module function `Block.name` and calls `member` with the name only, so the library never receives a function. A block whose library has this hook binds no name of its own, and an imported module may hold it. With a typed `field` hook too, the block is a component: each method sees the fields as locals, returns only the fields it changes and is merged into the state. A page can call only those written [`action`](#component-actions) |
| `rules(self: S, terms: list<string>): S` | Called once after the fields of a record that has [`rule` lines](#cross-field-rules), its composed structs' too. The terms are postfix: `.field`, `#3`, `%1.5`, `'text`, `+` for true, `-` for false and `0` for null, then the tests `==`, `!=`, `<`, `<=`, `>`, `>=`, and `&`, `\|`, `!`. `;` ends a rule. In a [`rule match`](#required-fields-by-case) `?` ends the test of a line, `*field` is a field it requires and `,` ends the line. ⚠️ Text can hold any of these signs, so look at the first character |
| `requiredPrimaryKey(self: S): string` | Require one `fn primaryKey()` that returns a string. |
| `optionalOnLazyLoad(self: S)` | Accept a void `fn onLazyLoad()`. The library function supplies the fallback when omitted. |
| `group(self: S, prefix: string): S` and `leaveGroup(self: S): S` | Enter a nested group, process its children and restore the enclosing state when execution continues past the group. |
| `modifyUse(self: S, guard: Guard): S` | Allow `->use(guard)` on a leaf. Apply modifiers in order before testing for a match. |
| `guardUse(self: S, allowed: bool, …options): S` | Make `->use(check, …)` on a leaf and `use: check` on a group lazy guards. The application calls `check(context(self))` only once `matches(self)` holds and passes the decision. Group labels such as `failure:` bind to the preceding guard. `to: handler` passes the path of the route with that handler as `to: string`, and `back: false` on a route that others are sent to. A handler without a route of its own, or with a path that needs values, is `KS_ROUTE_PARAM`. Requires `matches` and `context`. A library cannot export both `modifyUse` and `guardUse` |
| `settled(self: S): bool`, `send(self: S, answer: R): bool`, `request(self: S)` | Make `->after(f)`, `group(.., after: f)` and a block's `after:` available. `f(request, answer: R): R` runs for each answer of its routes, inner before outer, and `send` writes the last one. A function of another shape is `KS_TYPE` at its name |
| `guardAsks(self: S, allowed: bool): S` | Make `->asks(check)` and `asks: check` the budget of the [`ask` lines](#ask-a-model-about-a-field) of a body. Called only with `false`, before `invalid` or `refusal` gets the entry `limit`. The questions run in the application, so the library needs no grant for them |
| `ask<Word>(self: M, column: Self.Field?, values: list, except: any): bool` | On the library of a model: the word of an `ask` line, such as `askFree` for `free`. `column` is null for the key, `values` has one item for a scalar, and `except` is the key of the record that is being edited, or null. `true` passes. A throw is a failure of the server |
| `context(self: S): Context` | Supply an argument to the selected handler when it accepts a context. |
| `param(self: S, name: string): string?` and `reject(self: S, name: string): R` | Fill each named handler parameter after the context by name, then convert the text to the declared type. See [typed handler parameters](#typed-handler-parameters). |

**Guards stay in the application.** A guard hook never receives the function, so the library needs no delegation that the guard uses. Group guards run outermost first, then leaf modifiers in order. The first rejection skips later guards and the handler. Passing a precomputed `bool` reports `KS_ARGUMENT`. A non-`bool` result reports `KS_TYPE` at run time. A group parameter with a guard's label or option name reports `KS_SIGNATURE`, and a repeated guard label reports `KS_DUPLICATE`. A generic library `apply(f)` still needs every function value's delegations (see [function values](#function-values-and-callbacks)).

Use lower camelCase for method and modifier names. The compiler rejects `OnLazyLoad` and `->Use`, duplicate fields and methods, unknown members and missing required methods. A method receives the completed value as `self`. Declare its remaining parameters in order with the types from the signature. The result annotation can be inferred from the contract. Method parameters are required and typed. Defaults and flags belong on the block header. A method can call module functions and read immutable snapshots of enclosing values. Capturing a local function is unsupported. See [grant checks](security.md#grants-for-library-adapters).

**A `Self` hook parameter.** A hook such as `requiredHandle(self: S, item: Self): bool` takes the record the block declares. The library calls `self->handle(data)` with plain data, as `Self` is a map inside the declaring library. The method checks the record at its entry, so a missing field, a wrong type or a broken refinement is a catchable `Type` failure (`catch Type`), naming the declared field and never the input, and the method body never runs on it.

**The library controls timing.** Declaration captures the values of referenced locals. Each call to `self->primaryKey()` or `self->onLazyLoad()` runs the corresponding body with a fresh frame. The [example loader](../examples/blocks/model.kscript) returns early for a cache hit or missing row. Only a successful first fetch invokes `onLazyLoad`. A missing required method on a plain map fails with `KS_BLOCK_METHOD`. Converting a block to data and reconstructing a map does not transfer executable methods.

An exported declaration makes a zero-argument factory. For example, a separate `policies.kscript` file can contain the following check.

```kscript service
import "kscript/http" as http
import "kscript/policy" as policy

export policy HasAnswer {
    fn allowed(request: http.Request): bool => request.body != ""
}
```

Import the file as `policies` and use `policies.HasAnswer()` to construct a fresh value. With a direct import of `kscript/policy`, call `rule->allowed(request)` for a boolean. See [grouped routes](packages.md#grouped-routes) for passing a policy to a route.

A selection block can pass a function as the last argument to a child, such as `get("/", home)`. The compiler checks the function's result against the library's `handle` parameter. Inline bodies and named handlers follow the same first-match rules. See [text routes](packages.md#text-routes) and the [contract tests](../tests/typed_blocks.rs).

#### Typed handler parameters

**Experiment (F4).** When the library exports `param` and `reject`, a named handler can declare typed parameters after its context.

```kscript fragment
fn show(ctx: routes.Context, id: int): string => "book " + id->toString()
fn tagged(ctx: routes.Context, tag: slug, page: int = 1, note: string?): string { … }

routes {
    get("/books/:id", show)
    get("/tags/:tag", tagged)
}
```

| Rule | Detail |
| --- | --- |
| Source | `param(self, name)` returns the text for each parameter. `kscript/routes` reads the path segment, then the query |
| Rest of path | A final `:name*` segment names the parameter `name`. In `host` builds a literal path with `*` before the end, or on a group prefix, is `KS_ROUTE_PARAM`. Matching it is the routing library's job |
| Types | `int`, `float`, `bool`, `string`, every text-compatible [native type](native-types.md) and refinements of `int`, `string` or `handle`. Integers are canonical decimal text in 64-bit range, so `+7` and `007` reject. Booleans are `true` or `false`. Other types report `KS_TYPE` at the handler reference |
| Absent | A default applies. A nullable or optional parameter receives `null`. A required parameter rejects |
| Invalid | Text that fails conversion or a refinement rejects, even for a nullable parameter. It never raises `KS_TYPE` or `KS_OVERFLOW` |
| Reject | `reject(self, name)` answers in place of `handle`, outside any `fail` guard. The handler does not run, and a rejected value never reaches `fail`. `kscript/routes` answers 404 for a path parameter and 422 otherwise |
| Signatures | `param` must return `string?`. `reject` takes `name: string` and returns the `handle` result. Otherwise `KS_SIGNATURE` at the handler reference |
| Models | **Experiment (F15).** A [block-declared model](#block-declared-types) such as `book: Book` binds through its library's `bind(self, key: string): Self?`. `null` rejects. The record is checked against `Book`. A routes file needs no import for that: the file that declares the model imports its library. A model of a package needs both imports beside the routes or the handler. Otherwise `KS_TYPE`; a `bind` with another result is `KS_SIGNATURE` |
| Block references | A typed block header may name another block: `job Plan(queue: Reading) { … }`, or `alias.Reading` for an exported one. A referenced block is evaluated once per script: the binding is used as written, and `alias.Reading` is bound once to a hidden value that every reference shares. Inside a function the block is rebuilt where it is used, as a function cannot see script bindings. An unknown name is `KS_NAME`, a non-block `KS_TYPE`. A list works the same way, `job Digest(queues: [Reading, r.Far]) { … }`, and also declares the enum `Digest.queues` of the listed names (capitalised, no repeats, at most 256). A verb parameter typed `Self.queues`, such as `on: Self.queues? = null`, takes only one of those blocks, written as a bare word (`on: Reading` or `on: r.Far`). Another block or a variable is `KS_ENUM`. The word must also come from the module the header listed it from (an unknown alias is `KS_ENUM` too), and a local named like a listed block reads as that word; inside the library the value is its name as text. An anonymous block header such as `worker(queue: r.Far) { }` and an exported block that names another in its module work the same way. `alias.Name->method()` calls the method on the exported block, with the method's library imported by the caller. Unlike a header reference, each such call builds the block again, so keep block hooks free of effects, or keep the block once: `let reading = alias.Name()`. Not rewritten: blocks inside functions and `alias.sub.Name` |
| Guards | **Experiment (F16).** A declared lazy guard can take the same parameters after its context, as in `->can(canEdit)` with `fn canEdit(ctx: routes.Context, book: Book): bool`. They are filled before the guard runs, from path segments only, through the library's `pathParam(self, name: string): string?`. Without it, guard parameters are `KS_SIGNATURE`. A rejection skips both the guard and the handler. A model the guard binds is reused by later guards and the handler with the same parameter name, so `bind` runs once. Behind a guard that takes parameters, the handler's parameters also come from `pathParam`, never the query. When the route and its groups have literal paths, a handler parameter with no `:name` segment is `KS_ROUTE_PARAM` |
| Bootstrap | **Experiment (F17), `host` builds.** A top-level `bootstrap { routes("routes/api.kscript", prefix: "/api", use: auth) }` in the entry joins each listed file's single `routes { … }` block into one program block. Paths are literal and project-relative and names are program-wide. A `use:` guard and a `prefix:` cover the routes of their own file only, like a Laravel middleware group, so protect a path in every file that answers it |
| Resource children | **Experiment (F15).** When a library exports no function named like the child but has `export const <child>Children: string`, the child expands from that table. `resource("/books", books, key: "book")` adds one route per `action verb suffix` entry whose action `books` exports, with the `:key` segment replaced by `:book`. Without `key:`, the key is the first parameter after the context of the first keyed handler, and every keyed handler with parameters must declare it. The path and `key:` must be literals and the module must be an import. `only: [index, show]` routes those actions alone, and `except: [destroy]` all but those. `->name(books)` names each route after its action: `booksIndex`, `booksShow`, `booksUpdate`, so that `routes.url(booksShow, book: 7)` is its path. Without it the routes have no names. Other modifiers apply to every route |
| Editor | In a handler's parameter list, completion offers the `:name` segments of every route that names it, including enclosing group prefixes. `kscript check` warns `KS_ROUTE_PARAM` for a required parameter that no such path names. Both ship in developer builds only, to keep the production CLI within its size budget |

Only declared functions bind parameters. A local `fn` value with extra parameters fails to compile. Any parameter a path does not name can come from the query, including a defaulted one, so never use a defaulted parameter as an authorisation switch. Inline bodies and a library without `param` behave as before, so `ctx.params["id"]` keeps working. See the [handler parameter tests](../tests/handler_params.rs).

#### Handlers by kind

**Experiment (F22), `host` builds.** A handler or guard declares only what it uses. When the block library has no `context` hook, the compiler supplies **every** parameter by its kind. First match wins.

```text
fn show(book: Book): Book => book                              // JSON 200
fn index(page: int = 1): list => Book->page(page)               // query, unguarded routes only
fn store(user: auth.User, input: NewBook): routes.Redirect {    // provider + validated body
    return routes.redirect(bookPage, id: save(input, user))     // 303
}
fn owns(user: auth.User, book: Book): bool => book.owner == user.id
```

| Parameter | Source | Hook | Failure |
|---|---|---|---|
| The `request` hook's result type | The raw request | `request(self): Request` | none |
| A type `T` whose declaring module exports `provide(request): T?`, from a library the routes module **imports** | That library, called in the application | `unauthorized(self, name)`, else `reject` | non-nullable and `null`: the hook (401 in `kscript/routes`) |
| An interface (not a model) | A form, [read by the declared types](#read-a-form), else the JSON object, checked as it is | `form(self): map?`, then `input(self): map?`, `invalid(self, err: map)`, `reject` | no body: `reject`. Wrong shape: `invalid` with the path and expected type, never the value |
| A path name or block-declared model | The path (`pathParam`, `bind`) | `param`, `reject` | 404 |
| A scalar with a default or a nullable one | The query, **unguarded routes only** | `param` | 422 |
| Anything else | none | | `KS_ROUTE_PARAM` at the handler reference when the route's path is literal |

| Rule | Detail |
|---|---|
| Identity | A provider is chosen by the **declaration** of the parameter's type, never its name. A local `interface User` never reaches `auth.provide`. The routes module must import the provider's library itself, else `KS_TYPE`. The library never receives a function |
| Shared | A model or provided value that a guard supplies is reused by later guards and the handler: one `bind`, one `provide` per request |
| Guards | A guard takes the same kinds (`fn owns(user: User, book: Book)`), but never the body (`KS_ROUTE_PARAM`). Scalars are path only |
| Questions | The [`ask` lines](#ask-a-model-about-a-field) of the body run last, after the other parameters are bound, whatever their order |
| One body | A handler binds at most one body parameter. Fields the interface does not declare are dropped. A library without `form` gives both kinds through `input`, and then text converts to a number in JSON too. A function `form` that takes more than the block is the library's own and no hook. A body type that shares a name with an imported provider's type is `KS_TYPE`: qualify the provider |
| Results | The declared result picks the hook: an exact `handleX(self, value: T)` (such as `handleRedirect`), `handleText` for text, `handle` for the library's response type, else `handleJson(self, value: any)` for data. A hook must return the type `handle` returns, else `KS_SIGNATURE`. An inline body such as `get("/login") { return routes.external(url) }` uses the same exact `handleX`, and every `return` in it must give one kind of result (`KS_TYPE`). ⚠️ It has no `handleJson`: a struct of your own must fit the response type, or fails with `KS_FIELD` when the route runs. Use a named handler for data |
| Older handlers | A parameter whose type is the block library's own `Context` is `KS_RENAMED`. The diagnostic carries `fix`, and the editor offers it as a quick fix. A library that still exports `context` keeps the older shape |
| Editor | In a handler's parameter list, completion offers the path names, `request` and the lowercase name of each imported provider's type |
| Production | The resolver, providers, body binding and result hooks need a `host` build. The production CLI keeps F4 behaviour |

See the [injection tests](../tests/handler_injection.rs).

#### A mapped body

**`host` builds.** `->reads(Name)` reads the JSON body of a route through a [`json` mapping](#json-mappings) of its body type: `post("/repos", store)->reads(RepoApi)`. Problems name the sender's keys, also those of an `ask` line. A form keeps the names of the fields.

`->reads([Name])` reads a JSON list: `post("/repos", saveAll)->reads([RepoApi])` with `fn saveAll(repos: list<Repo>)`. A problem names the item too, such as `[1].owner.login`. Without this line a handler takes no list.

| Mistake | Code |
| --- | --- |
| The handler reads no struct body, or takes a list without `reads` | `KS_ROUTE_PARAM` |
| No mapping, one for another struct, or brackets that do not fit the handler | `KS_TYPE` at the name |
| A list of a struct with `ask` lines: they are for one body | `KS_TYPE` |
| Two of them | `KS_DUPLICATE` |
| A library that does not tell a form from JSON (no `form(self)`), or reads no list (no `inputList(self): list?`) | `KS_SIGNATURE` |
| `reads:` on a group | Refused like any unknown label |

Tests: `body_mapping::`.

#### A page for a refused form

**Experiment, `host` builds.** `->refused(page)` names a function of the application that shows a refused form again. The compiler calls it as it calls a guard, so the library never holds the function.

The line in the plan is `post("/books", store)->refused(bookPage)`, with `fn bookPage(form: web.Form): view.Html`. The [web chapter](web.md#show-a-refused-form-again) has the whole program.

| Refused by | What happens |
| --- | --- |
| The declared types | `refusal(self, err: map?): Form?` turns the failure into the form to show. `null` gives the answer of a route without a page, so a client that wants JSON gets it |
| A body that cannot be read | The same with `err` null. The library keeps the status, such as 413 |
| The handler: a thrown `Validation` with a list in `errors` | The same. `web.refuse` and a refused `Book->create(…)` throw one. Without `errors` it goes to `fail` |
| A guard, a path value, any other failure | No page. It answers as before |

| Rule | Detail |
| --- | --- |
| The page's parameters | The library's form once, then path segments, models, the request and provided values. What a guard or the handler bound is used again. A body is `KS_ROUTE_PARAM` |
| Its result | Markup of a view, or the library's own reply type. Plain text is `KS_SIGNATURE` |
| The reply | `handleRefused(self, form: Form, page: P)`, with the result of `handle`. `P` is `string` for markup or the library's reply. For a reply, `refusedHtml(self, markup: string): P` turns markup into one |
| `err.showable` | In every failure that reaches `invalid` or `refusal`, thrown ones too. It comes from the type of the handler's parameter |
| A failing page | Answers through `fail`. The page is called once |
| Mistakes | No body to refuse, `KS_ROUTE_PARAM`. Two pages, `KS_DUPLICATE`. A library without the hooks, `KS_SIGNATURE` |

⚠️ The page runs for a request that was refused, so nothing it shows may depend on the input being true. ⚠️ A thrown `Validation` can carry words of the application in `errors[].message`. The library shows them only for an entry with an empty `code`.

See the [form tests](../tests/typed_forms.rs).

### Block-declared types

A named block can declare a record type. The library opts in when the third parameter of `field` has the type `FieldType`, an interface it exports as `{name: string, nullable: bool, refinement: string?, default: any}`. This is the F7 experiment of elegant blocks.

```kscript service
import "kscript/orm" as model

type Title with [string] { max: 200 }

model Book(table: "books") {
    id: int,
    owner: string?,
    title: Title,
    days: int = 0
}

fn label(book: Book): string => "{book.title} ({book.days})"
fn column(c: Book.Field): string => c
echo column(title) == Book.Field.title
```

- A top-level block with a capitalised name declares `interface Book` and `enum Book.Field` in its module. `Book` also remains the block value, so `Book->find(7)` still works. A function or route handler can read `Book` too: the lowering adds a private zero-argument factory that rebuilds the same value wherever the name is not a local binding. `export model Book` exports both types, spelled `models.Book` and `models.Book.Field` by an importer.
- Each field type is an ordinary type annotation. An unknown type reports `KS_TYPE` at the field. A duplicate field reports `KS_DUPLICATE`. A name already used by a type reports `KS_DUPLICATE`.
- A default must be a scalar literal or a qualified enum member of the field type, or `null` for a nullable field. Other expressions report `KS_CONST`. A library whose `field` takes `typeName` rejects a default with `KS_SIGNATURE`.
- The library receives one descriptor per field: `name` is the base type (`int`, `string`, `map` and so on), `nullable`, `refinement` is the declared type as written (such as `Title`) or `null` for a core type, and `default` is the literal or `null`. A `FieldType` that declares `hasDefault?: bool` also learns whether there is one, so `= null` differs from no default. The library never sees source text.
- A `FieldType` that declares `fits?: fn(any): bool` gets a check for a field whose type says more than `name` does, such as a record, a list of records or enums, or a refined type. It says whether a value, such as one read from storage, is one the field takes. A library that keeps it in a `hidden` map can still write its value as JSON.
- A block takes at most 256 fields (`KS_SYNTAX`). A block interface with its own `Field` member is shadowed by the declared enum in `Book.Field.x`, so avoid that member name. Lowercase names and blocks inside functions declare no type. Records require every field. A default is data for the library, such as a column default, not a default for the record type. An importer writes `models.Book.Field.title`, or the bare member where a `Book.Field` is expected.
- Hover, go-to-definition and type completion include the declared types. `kscript describe` lists them. See the [block tests](../tests/typed_blocks.rs) and [contract tests](../tests/contracts.rs).

### Exposed models

A route handler returns a model only when its declaration says `exposed`. The rule belongs to the model library: it has an `exposed: bool = false` parameter on `block`, as `kscript/orm` does. The two lines marked `KS_EXPOSE` are refused when a route uses them.

```kscript service
import "kscript/orm" as orm

orm User { id: int, passwordHash: string }
orm Post(exposed) { id: int, title: string }

fn post(): Post => {id: 1, title: "Hi"}          // returned
fn user(): User => {id: 1, passwordHash: "x"}    // KS_EXPOSE
fn rows(): list => User->rows(10)               // KS_EXPOSE, the list has no type
```

| Handler result, in a program that holds an opted-in library | Outcome |
| --- | --- |
| Scalar, string enum, refinement, or a struct, tagged enum or `list<T>` made only of these and exposed models | Returned |
| An unexposed model, on its own, in a list, or in a field of a struct or tagged enum | `KS_EXPOSE`, naming the model |
| An exposed model with a field that holds an unexposed one, directly, in a list or in a relation | Returned without that field. `kscript check` and the editor warn `KS_SKIPPED` at the handler, naming the field |
| `any`, `map`, untyped `list`, a function, or a type holding one. This includes a handler with no declared result | `KS_EXPOSE` |
| The block library's own `handle` type, such as `web.Response` | Returned |

- `exposed`, `exposed: true` or `exposed: false` must be written. A variable or expression is refused.
- To return part of a model, declare a struct with the public fields and return the model as it. Only those fields are kept.
- ⚠️ The check reads the declared type of the handler's result. Text the program builds itself (`user->toJson()`), view markup, thrown payloads a library's `fail` hook writes out and function values handed to a library are not checked.
- ⚠️ `map` and `any` fields inside the library's own `handle` type are trusted. A typed `handleX` type with such a field is refused.
- An exposed model composes only exposed ones. `orm Admin(exposed) with [Secret]` is `KS_EXPOSE` where it is declared, also when `Secret` comes through another record.
- ⚠️ Fields written out are the author's choice. A `Secret` value assigned or returned as an exposed model or struct that declares the same fields, such as `{id: int, hash: string}`, passes, and those fields are sent. So does a derived field, `hash from Secret`. Declare only the public ones.
- A field is left out by checking the value against a copy of the type without it, on the VM and in standalone programs. A field the compiler cannot see through still refuses the whole result, and so does a tagged enum whose payload would lose a field.

Check: `cargo test --locked --all-features --test it model_exposure::`.

### Model IDs and relations

The library supplies both types. The compiler gives each model its own ID type, describes each relation and never adds a query.

```kscript service
import "kscript/orm" as orm

orm User(table: "users") { id: orm.Id, name: string, posts: orm.HasMany<Post>(by: .author), profile: orm.HasOne<Profile> }
orm Post(table: "posts") { id: orm.Id, author: User.Id, editor: User.Id?, title: string, tags: orm.ManyToMany<Tag> }
orm Tag(table: "tags") { id: orm.Id, name: string, posts: orm.ManyToMany<Post> }
orm Profile(table: "profiles") { id: orm.Id, user: User.Id(unique), bio: string }

let user = User->with([.posts])->find(1)   // the user with its posts, or null
```

| Rule | Detail |
| --- | --- |
| ID type | A field typed as the library's exported `Id` declares `User.Id`, with the library's rules. The first such field counts. An importer writes `models.User.Id` |
| Mixing IDs | A `Post.Id` where a `User.Id` is expected is `KS_TYPE`, also for a `list<Post.Id>` and a written list. A plain `int` is checked against the rules, so `find(7)` and route text still work |
| ⚠️ Not caught | IDs are plain scalars when run. A value whose static type is lost carries no model: `a ?? b`, a ternary, `if` as a value, `list->push(id)`, `list[0]`, `any`, a map kept in an untyped binding, a record literal inside a list literal, a literal given to a union of structs, and a whole record passed as another record with the same fields. A library parameter declared `map` is untyped too: `create(values)` and `update(id, changes)` of `kscript/orm` take another model's ID |
| The other side | `author: orm.BelongsTo<Author>` is the one record that a field of this model points to. The library receives `by` (this model's field), `toKey` and `model`. It needs one field typed `Author.Id`, or `(by: .author_id)` |
| Relation | A field of a one-parameter generic record the library exports, such as `HasMany<Post>`, when its `FieldType` declares `relation?`. The library receives `{kind, by, model}` |
| Linking field | `by` is the one field of the other model typed as this model's ID. With several, the relation names one: `(by: .author)`. None, an unnamed choice, a field of another type, or a model without its own ID is `KS_RELATION`. In a model related to itself, its own ID does not count: `parent: Cat.Id?, kittens: orm.HasMany<Cat>` |
| Default table | When the library's `block` takes `table: string? = null`, a model without `table:` is named in snake case and plural: `BlogPost` is `blog_posts`, `HTTPLog` is `http_logs`. `kscript/orm` does this. See the endings below |
| Shared table | Two models on one table are `KS_DUPLICATE`, unless both write `table:`. This covers other files, libraries, models declared inside functions and blocks, casing (`HTTPLog`, `HttpLog`) and a default equal to a written `table:`. No model may share a hidden link table, with or without `table:`, because it would read and write the pairs. Write `(through: PostTag)` to use your own model |
| Written table | With such a library, `table:` is text or a constant. Anything computed, `null` included, is `KS_CONST`. A direct `orm.block(..)` call is not a model declaration and is not checked |
| Many to many | The record named `ManyToMany`. Both models need an `Id`. The library receives `by` and `to`, the link table's columns for this model's ID and the other's: each model's name in lower case with underscores, `BlogPost` as `blog_post`. It creates the table |
| `(through: PostTag)` | Your own link model instead. It needs one field of each model's ID type. The library receives those as `by` and `to`, and the model as `through`. When both models are the same, `by:` names the field with this model's ID: `(through: Follow, by: .follower)` |
| Link model required | A model linked to itself, or any two relations in the program whose hidden tables would share a name: two to one model, models of one name in two files, or `Blog` with `PostTag` beside `BlogPost` with `Tag`. Also when only the other side has a link model (`KS_RELATION`) |
| Primary key | The library also receives `key` and `toKey`, the fields the IDs come from, so it can refuse a model whose primary key is another field |
| Relation from `with [..]` | One with options is `KS_RELATION`. Write it in the model |
| Two models naming each other | Allowed. The described `model` lists its own relations with `model: null`, so `list<Self.Field>` loads one level. [`list<Self.Path>`](#paths-of-relations) loads as many as the caller names |
| Other file | The other model's file must be imported directly, else `KS_RELATION` |
| `list<Self.Field>` | A verb such as `with` takes `[.posts, profile]`, written in place. An unknown field is `KS_ENUM`, a variable is `KS_ARGUMENT` |
| Exposure | A relation to an unexposed model is [left out of a response](#exposed-models) |
| JSON | `kscript/orm` leaves a relation out until `with` loads it. A loaded one is written under the field name: `"posts": [...]` (`[]` when empty), `"profile": {...}` or `null`. It uses `jsonAs`. ⚠️ That JSON does not check back into the model |

Default table endings apply to the whole name. There are no irregular plurals, so write `table:` for those (`Person` would be `persons`). Name a model in the singular.

| Name ends in | Table adds | Example |
| --- | --- | --- |
| A consonant and `y` | `ies` for the `y` | `Category` is `categories`. `Day` is `days` |
| `s`, `x`, `z`, `ch`, `sh` | `es` | `Status` is `statuses`, `Box` is `boxes`, `Branch` is `branches` |
| Anything else | `s` | `Book` is `books` |

#### The ID of one of several models

```kscript service
import "kscript/orm" as orm

orm Comment { id: orm.Id, target: Post.Id | Video.Id, text: string }
orm Post { id: orm.Id, comments: orm.HasMany<Comment> }
orm Video { id: orm.Id }

fn title(target: Comment.target): string => match target {
    Post.Id => "post {target.id}"
    Video.Id => "video {target.id}"
}
let note: Comment = {id: 1, target: {type: "post", id: 3}, text: "Hi"}
echo title(note.target)
```

| Rule | Detail |
| --- | --- |
| Value | `{type: "post", id: 3}`. `type` is the model's name in lower case with underscores, `BlogPost` as `blog_post` |
| Type name | `Comment.target`, for a parameter or result. The form with the vertical bar is written only in a model's field |
| Reading | `match` first. Arms are the IDs as the file writes them, `Post.Id` or `models.Post.Id`, and every one is named or the match ends with `any`. Inside an arm `target.id` is that model's ID |
| Mixing IDs | In a literal, `{type: "post", id: video.id}` is `KS_TYPE`, and so is a `type` the field cannot hold. In a literal `type` is text or a constant, else `KS_CONST`. A `catch` after the literal changes none of this. For a `type` known only when run, check untyped data as `Comment.target`. A bare ID is refused, because it does not say its model. ⚠️ The [cases above](#model-ids-and-relations) that lose an ID's model lose it here too |
| Parts | 2 to 32 IDs of models of one library. No `?`, default or `list`. Two models of one name, or of one `type` such as `HTTPLog` and `HttpLog`, are `KS_DUPLICATE` |
| The other side | `orm.HasMany<Comment>` on `Post` matches the field and its `type`. It counts as a linking field, so a second one needs `by:`. A link model cannot use such a field |
| Library | `FieldType` declares `targets?: list<string>` and `Relation` declares `target?: string`, else the field is `KS_RELATION`. `name` is the type of the IDs |

⚠️ Not built: loading the target itself through `with`. Match, then `find`.

Check: `cargo test --locked --all-features --test it -- model_relations:: default_tables:: polymorphic_ids::`.

### Component actions

**Experiment, `host` builds.** A component keeps its own values between clicks. A page can call only what it declares as `action`. Everything else is private to the program.

````text
import "kscript/component" as component
import "kscript/view" as view

component Cart {
    owner: string
    gone: list<int> = []

    action remove(id: int) => {gone: gone->push(id)}
    fn reset() => {gone: []}   // no page can call this

    ```html
    <k:for item in left(owner, gone)><button on:click={remove(item.id)}>Remove {item.name}</button></k:for>
    ```
}

fn home() => ```html
    <h1>Cart</h1>{Cart(owner: "ann")}
```
````

An action has the same body as a component `fn`: it sees each field as a local and returns the fields it changes. Returning nothing changes nothing.

| Generated | Meaning |
|---|---|
| `Cart(owner: "ann")` | The live component as `view.Html`. It takes each field by name, and a default may be left out. Only this one keeps its values and can be pressed |
| `Cart.Action` | A closed enum of the declared actions. A `fn` is never in it. Not generated without an action |
| `Cart.apply(this, action, input: map): Cart` | Runs the named action and returns the next state. It stores nothing |
| `Cart.view(this)` | The markup of one state, for a test or a mail. It is a [typed view](#typed-views), with no `<k:layout>` |
| `Cart.dispatch(this, action, input)` | `view` of what `apply` returns |

A state value is a literal with its type: `let now: Cart = {owner: "ann"}`.

#### Calls

| Write | Detail |
|---|---|
| `on:click={remove(item.id)}`, `on={remove(item.id)}` | A button that runs the action with these values. They are checked like any call (`KS_TYPE`, `KS_ARGUMENT`). Without parameters, leave the brackets out |
| `<form on:submit={save}>` | A real POST form. Each parameter needs one `bind={parameter}` or an `<input name="parameter">` in it (`KS_ARGUMENT`), and `on:submit={move(item.id)}` gives the first ones itself |
| `on:click={draw}` | Draws again. An action that you name `draw` runs instead |
| `on:EVENT.word={action}` | Any element. The library names its events, their words and the inputs that each fills. An unknown event or word is `KS_VIEW` with those that exist. `click` is for a `<button>` only |
| `on:input.1s={save}`, `on:change={save}` on a form | Only with the action of its `on:submit`, which it sends by itself |
| `on:done.NAME.ACTION={call}`, with `.page` | After that action of a component. What the call leaves open must be an input of it that is always there (`KS_ARGUMENT`), of the same type (`KS_TYPE`) and not hidden (`KS_HIDDEN`) |
| `drag.kind={value}`, `on:sort.kind`, `on:drop.kind` | Without a kind, it is the name of the component in lower case |
| `{Part(args, later: "text")}` | Draws the text, and the part once it is due. A field cannot be named `later` (`KS_DUPLICATE`) |
| `disabled={expression}` | The press is not offered while it is true, and the server refuses it |
| Where a form posts | ⚠️ No component's `html` fence can hold `formaction`, `formmethod` or `<base>` (`KS_VIEW`). Markup inserted from another view is not checked for them |
| The library | `on:` and `bind` need a component library that draws live pages, `KS_VIEW` otherwise |

#### Bound inputs

| Rule | Detail |
|---|---|
| `bind={title}` in an `on:submit` form | The parameter `title` of that action. A name that the action does not declare is `KS_NAME` |
| `bind={query}` anywhere else | The field `query` |
| Words after `bind` | `bind.live`, `bind.live.500ms`, `bind.change`, `bind.blur`, and `bind.address` for a field. Another word is `KS_VIEW` |
| It writes | `name`, and the value or the choice that is set. Do not write `name`, `value` of a text input, `checked` or `selected` beside it |
| The control must send the type | One tick box is a `bool`, tick boxes with a `value` or `select multiple` are a list, `type="file"` is an `Upload`. A wrong one is `KS_TYPE` and names the right one |
| `{error(title)}` | What is wrong with that input. A name without an input is `KS_NAME` |
| Reading | An input is read [as a form field](#read-a-form) of its type. A blank `int?` is `null`. A `bool` or list that is not sent is `false` or `[]`, and anything else is `KS_FIELD` |
| Failed inputs | The `Validation` has `errors`, a list of `{code, path, expected}`. A failing item is named, such as `ids[1]`. No submitted value is included |

#### Computed values

| Rule | Detail |
|---|---|
| `computed name(): Type` | Read as `{name()}` in the markup and in other computed values. It is not a field, an input or an action. An action, a `fn` and code outside the component cannot call it. It takes no parameters, guard or add-on, and its type is required (`KS_SIGNATURE`). Needs a [typed view](#typed-views) |
| Pure | A computed value reads only the fields. Output, any host call such as the clock or a file, a call through a function value, an [add-on that keeps results](#keep-a-result), and a value that reaches itself are `KS_COMPUTED`. Everything it calls is checked too |

`computed` is a word only before a name and `(` inside a named block.

#### What a press may do

The component library carries out a press. The compiler gives it one function for each component, which checks the press against the page that was just drawn.

| Rule | Detail |
|---|---|
| Offered | The action and its values must equal one that the markup wrote for this visitor. A button inside a `k:if` that is not taken was not written |
| Fields | Only a field that an action returns or a control binds is kept. The page passes the others in again |
| Never kept | A `hidden`, `private` or `private set` field, and a model that is not exposed, at any depth. An action that returns one does not build (`KS_HIDDEN`, `KS_PRIVATE`, `KS_EXPOSE`) |
| Passed in | The library gets each field, or property such as `row.id`, that an action reads. A press is refused when the page now passes another value. A field that only the markup reads may change |
| Another package | May declare components. It may not call the library's page functions itself (`KS_GRANT`) |
| A state that no longer fits its types | Starts again from what the page passes |

What the library signs and refuses is in [security](security.md#live-components).

#### Looks for windows and terminals

**Experiment, `host` builds.** `html` is how a component looks on a page. `look NAME` is how it looks for the library imported as `NAME`. The state and the actions are the same.

````text
import "kscript/component" as component
import "kscript/view" as view
import "kscript/desktop" as ui
import "kscript/terminal" as terminal

component RecipeCard {
    title: string
    likes: int = 0
    action like() => {likes: likes + 1}

    ```html
    <h3>{title}</h3><button on={like}>Like ({likes})</button>
    ```

    look ui => ui.column([
        ui.text(title, variant: "title"),
        ui.button("Like ({likes})", like),
    ])

    look terminal => terminal.text("{title}: {likes} likes")
}

let card: RecipeCard = {title: "Pancakes", likes: 0}
ui.window("Recipe", card, RecipeCard.ui)
terminal.print(RecipeCard.terminal(card))
````

| Rule | Detail |
|---|---|
| Generated | `RecipeCard.ui(this: RecipeCard)`, with the result type of the library's `look`. It can be called or passed as a value |
| Body | `=>` and one expression, or a block with `return`. Not checked by the view library, so no `html` fence is needed beside it |
| What it reads | Each field as a local, each `computed` as `name()`, and each `action` and `fn` as a function. Call one with a type parameter as `RecipeCard.name(this, …)` |
| Actions | `like()` returns the whole next state and changes nothing. Its parameters are the inputs without a default. A `->can` guard still runs on every call |
| The library | Opts in with `export fn look(value: T): R`. `T` and `R` are `string` or a type the library exports. It is given what the body returns and may check or clean it |
| Another file | An exported component exports its looks: `cards.RecipeCard.ui(card)` |

| Mistake | Result |
|---|---|
| `look window` with no import called `window` | `KS_IMPORT` |
| An import that exports no such `look` | `KS_SIGNATURE` |
| Two looks for one import, or a member with its name | `KS_DUPLICATE` at the look |
| A field, `computed` or handler named `this`, or as any other import of the file, in a component with a look | `KS_DUPLICATE` at the member |
| A body that returns something else than `T` | `KS_TYPE` |

`look` is a word only before a name and `=>` or `{` inside a named block. ⚠️ `ui` inside the look is the import, so no field can be called `ui` in that component. The component's own names (`apply`, `view`, `dispatch`, `Action`, `Patch`, `Field`) cannot name a look.

Check: `cargo test --locked --all-features --test it component_looks::`.

#### Components in other files

`export component` shares one between files:

```text
import "./cards.kscript" as cards            // or: import "./cards.kscript" { IssueCard }

let state: cards.IssueCard = {issue: issue}
let next = cards.IssueCard.apply(state, cards.IssueCard.Action.close, {})
let html = cards.IssueCard.view(next)
```

| Another file can use | It cannot use |
|---|---|
| The live component `cards.IssueCard(issue: issue)`, the state type and its `Field` enum | A `fn` or `computed` of the component (`KS_PRIVATE`, or `KS_FIELD` for a computed value) |
| `Action`, `apply`, `view`, `dispatch` and its [looks](#looks-for-windows-and-terminals) | `cards.IssueCard` as a value |
| An action called directly, with its `->can` guard | Anything of a component that is not exported |

The markup, guards and imports are those of the file that declares the component. ⚠️ A field or input type that the file does not export stays unnameable elsewhere, as with an exported struct.

| Mistake | Result |
|---|---|
| `on={reopen}` naming a `fn` | `KS_VIEW` at the reference. Write `action` where the method is declared |
| `on={nope}`, or `on=` on anything but a `button` in a typed view | `KS_NAME`, `KS_VIEW`. The same for `on:submit=` on anything but a `form` |
| `apply` with an unknown action | `KS_ENUM`. Bind posted text with `let action: IssueCard.Action = text catch Type => …` |
| An input that is missing, mistyped or not declared by the action | A catchable `Validation`. The action never runs |
| A returned field that breaks its refinement or type | A catchable `Validation`, unless the action writes its own result type |
| `->can(policy)` on an action where the policy takes a parameter | `KS_SIGNATURE`: it would check what the client sent. The guard also holds for `apply`, `dispatch` and a direct call |
| `action`, `computed` or `look` in any other block | `KS_SIGNATURE`, or `KS_VIEW` in a `view` |
| An action called `apply`, or a member called `view` or `dispatch` beside a view library | `KS_DUPLICATE` |

`kscript/component` and `kscript/routes` answer the presses ([guide](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-component/README.md)).

`action` is a word only before a name and `(` inside a named block, so fields and variables may use it. A typed view asks its library for the button's attributes through `control(name: string): string`. A handler can return the view itself: `Html`, or a `declare` result when the block exports `handleHtml(self, value: string)`. A `declare` result without that hook is `KS_TYPE`, so it never falls through to `handleJson`.

⚠️ Input is checked before an action's `->can`, so a refused caller with bad input gets `Validation`, not `Forbidden`. ⚠️ A policy on a `fn` that an action calls does see what the action passes it, so never pass client input to a permission check. ⚠️ An action that returns a `map` it was sent lets the client set any field. ⚠️ Code that calls `apply` with a request of its own checks the session, origin and permission itself. ⚠️ Arithmetic overflow stays a fatal limit. ⚠️ A sealed field type such as `view.Html` is refused.

Evidence: [`tests/live_components.rs`](../tests/live_components.rs), [`tests/component_actions.rs`](../tests/component_actions.rs), [`tests/component_dispatch.rs`](../tests/component_dispatch.rs), [`tests/view_handler.rs`](../tests/view_handler.rs).

### View declarations

**Experiment.** `view BookPage(book: Book) { ```html … ``` }` declares a function. It needs a view library imported as `view`: one that exports `sealed type Html with [string]`. The function returns `view.Html` ([typed views](#typed-views)). `export view` exports it.

| Aspect | Detail |
|---|---|
| Lowering | `fn BookPage(book: Book): view.Html { … }`: the literal markup joined with each slot, escaped for its place |
| Checks | [`views::check`](../src/views.rs) with the parameters as slots and no handlers. A slot nobody declared is `KS_NAME`, a slot in an event, `srcdoc` or other URL sink or any handler is `KS_VIEW` |
| Field paths | `{book.title}` is an expression with its place in the markup, so an unknown field is `KS_FIELD` there |
| URL slots | A slot is allowed only in `a href`, `img src` and `form action`, and only when the value opens with the slot or with a literal `/` (not `//` or `/\`), `#` or `?`. For a slot that opens it the library allows only `http`, `https`, `mailto` and `tel` (`href`) or `http` and `https` (`src`, `action`) schemes or a relative URL. It percent-encodes every other one |
| Markup shapes | A slot straight after `<` or `</` is `KS_VIEW`, as is `<![CDATA[`. Foreign content (`svg`, `math`) is tracked by depth, so a nested end tag never reopens HTML. A slot that opens a URL followed by a literal `:` before `/`, `?` or `#` is `KS_VIEW` (no scheme built across slots). `data-*` names that libraries read as code (`data-hx-*`, `data-bind`, `data-ng-*`, …) are not slot attributes. The library also refuses an empty value inside a path, and an empty or `/` value that opens a URL before a literal `/` or `\` |
| Raw text | `script`, `style`, `xmp`, `iframe`, `noembed`, `noframes` and `noscript` bodies stay verbatim. A declared name or method in `{…}` there is `KS_VIEW`, so a slot never looks filled when it is not. Other braces are code |
| Refused markup | A slot written where it could extend `</textarea` or `</title`, a quote in an end tag, `<plaintext>`, a `<template>` in `<select>`, a `<noscript>` body with an unfinished tag, comment or raw text element, a `<` inside a raw text or `title`/`textarea` element in `<svg>`, `<math>` or `<select>`, a slot inside `<svg>` or `<math>` (the parser's rules differ there), `foreignObject`, `mi`, `mo`, `mn`, `ms`, `mtext`, `annotation-xml` or markup in `desc` there, an unclosed tag, comment or raw text element and a `<!--` inside `<script>` are `KS_VIEW` |
| Errors | Name not capitalised, a parameter that is not `name: Type`, a second fence or any other child is `KS_VIEW`. A duplicate parameter is `KS_DUPLICATE` |
| Parameters | Types as for functions, `T?` and `= default` included. No named choices |
| Editor | In an html fence, hover, definition, references and rename treat `{book.title}` as the expression it stands for (parameter, then field types), and `on={action}` reaches its `fn`. Completion offers the parameters or fields after `{`, the fields of the slot's type after `.`, and the methods after `on={`. A component's fields and methods use the same rules, also in its methods and as `Card.add` or `Card.Action.add`. ⚠️ A component's fields, methods and inputs do not rename: state keys and posted names are data the editor cannot find. A computed value, the component and the types it names do. Covered by [`tests/lsp.rs`](../tests/lsp.rs) |
| Evidence | [`tests/view_html.rs`](../tests/view_html.rs): both backends, and the compile errors with spans |

#### Markup without a fence

A view's block may hold the markup itself. It is the same text as the fence: the same checks, escaping and `k:` tags, and errors at the same places.

```kscript fragment
export view Card(title: string) {
    <article><h1>{title}</h1></article>
}
```

The block is markup when it starts with `<` or `{name`. Its closing `}` ends the last line (`view Site { <hr> }` on one line also works). Where a brace could be read two ways the compiler refuses it:

| Written in the block | Result |
| --- | --- |
| A literal `}` in view text | Write `&#125;`, or use the fence |
| A literal `{` that opens no slot | Write `&#123;` or `\{` |
| `{` or `}` inside a tag, other than `attribute={value}` or a slot in a quoted value | `KS_VIEW` |
| `{` or `}` inside `<style>`, `<script>`, `xmp`, `iframe`, `noembed` or `noframes` | `KS_VIEW`. Use the fence |
| A `}` in text, comments aside, that does not end a line, or has `<` after it | `KS_VIEW` |

Comments (`<!-- -->`), `k:` tag headers and `<k:raw>` bodies keep their braces. The formatter leaves the markup, indentation included, as written.

#### A function that returns a fence

A function whose whole body returns one `html`, `css` or `javascript` fence needs no result type, and `kscript check` warns (`KS_RETURN_TYPE`) when one is written. `css` and `javascript` fences are `string`s. In a file that imports a typed view library as `view`, an html fence is a [typed view](#typed-views) returning `view.Html`:

````kscript
fn greeting(name: string) => ```html
<p>Hello {name}</p>
```
````

| Case | Result |
| --- | --- |
| No result type, or `view.Html`, with a typed `view` import | A typed view: the same checks, escaping and `k:` tags |
| Another result type, such as `string` | The fence's text, unchanged, for templates a library fills in |
| No typed `view` import | The fence's text, a `string` |
| `let` lines before the `return`, and the result type `view.Html` | A typed view with [locals](#locals-of-a-view). The type is needed here |
| A function inside another one, or a function value such as `fn(row) => …` | The same rules. Its slots may also use the names around it |
| Other statements before the `return`, or a generic function | An ordinary function: the fence is text |

### Typed views

**Experiment.** A `view` compiles to code that returns `view.Html`. No template runs at run time.

````kscript fragment
export view Card(book: Book, note: string?, done: bool = false, content: view.Html? = null) {
    ```html
    <li title={note}><input checked={done}><a href="/b/{book.id}">{book.title->upper()}</a>{content}</li>
    ```
}
export view Shelf(books: list<Book>) {
    ```html
    <k:layout Site(title: "Books") />
    <k:if (books.length == 0)><p>None</p><k:else /><k:for book in books>{Card(book, null)}</k:for></k:if>
    ```
}
````

| Written | Meaning |
| --- | --- |
| `{expr}` | Any expression that starts with a name, calls included. `{ x`, `{1}` and `\{` are literal |
| `<k:if c>` `<k:else if c />` `<k:else />` `</k:if>` | Branches |
| `<k:for x in xs>`, `<k:for i in 0..n>`, `<k:for key, value in map>` `</k:for>` | The meaning of KScript `for`. A list has no index form |
| `<k:match e>` `<k:case p />` … `<k:else />` `</k:match>` | The first case equal to `e` |
| `<k:let n = e />` | A local of the enclosing block |
| `<k:layout V(args) />` | First in the fence. The rest becomes `content:` of `V`, which declares `content: view.Html`. At most 8 deep |
| `<k:page value>` `</k:page>` | Around the whole view: [the document](#the-document-of-a-page) |
| `<k:raw>` `</k:raw>` | The body is copied as written: braces are literal and no slot or tag is read. It must be complete HTML |
| `name: T?`, `name: T = value` | Nullable parameters and defaults |

`k:` tags are written in lower case and sit in element text (a comment may mention them). A tag's header is KScript: the first `>` outside brackets and strings ends it, so `->`, `=>` and `>=` do not. So that `a > b` can never end a tag early, an opening tag takes no space before its `>`, the text after it holds no bare `>` up to the next tag (write `&gt;`), and a comparison goes in brackets: `<k:if (a > b)>`. A comparison written with no space, such as `a>b`, reads as the tag `a` followed by the text `b`; the closing `>` you meant then makes it an error. The retired `{if}`, `{for}`, `{end}` and other brace directives are `KS_VIEW` errors that name the new form. Editors read braces and tag headers as KScript: completion, highlighting and errors work inside them, and each `<k:if>`, `<k:for>`, `<k:match>` and `<k:page>` pairs with its closing tag.

#### Locals of a view

A typed view may start with `let` lines, before its fence. They are ordinary locals: any expression, an optional type, and the usual scope and errors.

````kscript fragment
view Page(post: Post, content: view.Html) {
    let title = post->fullTitle()
    ```html
    <title>{title}</title><h1>{title}</h1>{content}
    ```
}
````

| Rule | Detail |
| --- | --- |
| What may come before the fence | Only `let`, all of it before the fence. `var`, `echo`, a loop or a second fence is an error |
| Where | A `view`, and a function that declares `: view.Html`. The markup must be a fence: unfenced markup takes no `let` lines |
| Not in | A component (use `computed`) or a view kept as source: `KS_VIEW` |
| Inside `<k:for>` or `<k:if>` | `<k:let n = e />` |
| A value that belongs to a type | A struct method, as in `{post->fullTitle()}` |

#### The document of a page

`<k:page value>` writes the doctype, `<html>`, `<head>` and `<body>` from one typed value of the view library. A page uses `<k:layout Site(…) />`, and `Site` uses `<k:page>`.

````kscript fragment
view Site(title: string, theme: string?, content: view.Html) {
    let full = "{title} · Books"
    ```html
    <k:page view.Page(title: full, lang: "en", url: "https://e.org/", styles: ["/assets/app.css"])>
      <head><link rel="stylesheet" href="https://e.org/badge.css"></head>
      <body class={theme}><main>{content}</main></body>
    </k:page>
    ```
}
````

| Part | Rule |
| --- | --- |
| The value | Any expression of the library's own `Page` type: `view.Page(…)`, `<k:page p>` or a call. A `map`, `any` or nullable value is `KS_TYPE`, and an unknown field is `KS_LABEL`. It is read before the page, so it sees `let` lines but no `<k:let>` of the page |
| Position | Once, around everything. Not with `<k:layout>` in the same view, and not in a component |
| `<head>` | Optional, first, without attributes. It holds only `link`, `meta`, `script`, `style`, `noscript` and `template`, with the usual slots in their attributes, and `k:` tags. Text is `KS_VIEW`, a `{html}` slot and text in `<k:raw>` included: a browser would start the body there. A `<k:let>` in it stays in it |
| `<body …>` | Optional, around everything after the head. Write it for its attributes, which keep their usual slots. Without it a plain `<body>` is written |
| Written by hand in the page | `KS_VIEW` for a doctype, `html`, `title`, `base`, a charset, `viewport`, `description`, canonical or `hreflang` link, `og:type`, `og:title`, `og:description`, `og:url`, `og:image`, `og:locale`, `og:locale:alternate` or `twitter:card`, in `<k:raw>` too. So that none hides, `rel`, `name`, `property` and `http-equiv` of a `link` or `meta` hold no `&`. An svg keeps its own `title`. Tags inside an `{html}` value are not seen |

The compiler writes no tag itself: it calls `view.page(value, head, body)`. The [`kscript/view` guide](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-view/README.md#the-document-of-a-page) lists the fields and what each writes.

| Slot | Value |
| --- | --- |
| Element text | `Html` unchanged (`Html?` shows nothing when null). Anything else is escaped |
| `title`, `textarea`, a quoted allowlisted attribute | Escaped. `Html` is `KS_TYPE` |
| `href`, `src`, `action` | As above: the value that opens the URL is checked, later parts are percent-encoded |
| `<link rel="canonical" href="{url}">`, also `alternate`, `next`, `prev`, `author`, `license`, `help` and icons | A checked URL, `http`, `https` or relative. The literal `rel` comes first |
| `<script src="/js/{name}.js">`, and `link` with `rel="stylesheet"`, `modulepreload`, `preload`, `manifest` or `prefetch` | The address starts with a literal `/`. Each slot is one plain file name: letters, digits, `-`, `_` and `.` |
| `<meta name="description" content="{text}">` | Escaped. The literal `name` or `property` comes first and is one that only describes the page: `description`, `keywords`, `author`, `robots`, `theme-color`, `color-scheme`, `csrf-token` and similar, or `og:…`, `twitter:…`, `article:…` and the other social ones. One that holds an address, such as `og:url`, `twitter:image` or `article:author`, takes a checked URL. `http-equiv`, `referrer`, `viewport` and unknown names take no slot |
| `hreflang` | Escaped |
| `disabled={done}` and other boolean attributes, unquoted | A `bool`. The attribute is left out when false |
| `title={note}` and other allowlisted attributes, unquoted | Quoted and escaped, left out when null |
| `style="--c:{color};--pad:{n}px"` | Each slot is one value of a property you wrote: an `int`, a `float` or a `string` that holds one colour (`#8A50FF`), word, number or gradient. Anything else fails when the view runs. Beside a slot, only `calc`, `clamp`, `max`, `min`, `var`, `rgb`, `rgba`, `hsl`, `hsla`, `rotate`, `scale`, `translate`, `translateX`, `translateY` and the CSS gradients may be called, with no quote, comment, escape or `url(` |
| `viewBox="0 0 {w} {h}"`, `width`, `cx`, `transform="rotate({a})"`, `dur="{n}s"` and other svg numbers | An `int` or a `float`, else `KS_TYPE` |
| `fill="{color}"`, `stroke`, `stop-color`, `flood-color`, `lighting-color`, `color` | One colour or word, as in `style` |
| `fill="url(#ring-{id})"`, also in `clip-path`, `mask`, `filter`, `marker-*` | An id on the same page, percent-encoded |
| `d`, `path`, `points` inside `<svg>` | Escaped |
| `<script type="application/json">{data}</script>`, or `application/ld+json` | The value as JSON, with `<`, `>` and `&` written as JSON escapes. The slot is the whole body. `{data}` and `{data->toJson()}` are the same. Hidden and private fields stay out, and an [unexposed model](#exposed-models) or `any` is refused, as is `toJson` with an argument (`KS_VIEW`): build a struct to choose fields. A `string` is written as a JSON string, whatever it holds |

Inside `<svg>`, text, `href`, `to`, `from`, `by`, `values`, `attributeName` and event attributes take no slot, and `<math>` takes none at all. These rows are for typed views only. A whole `style={x}` is refused: choose between two values with `{small ? 24 : 48}`, or between two elements with `<k:if>`.

The library contract, besides the sealed type:

| Export | Use |
| --- | --- |
| `escapeValue(value: any): string` | Text, `title`, `textarea`, attributes |
| `escapeUrl(value: any, attribute: string, next: string): string` | The value that opens a URL. `next` is the literal character after it. Refuses unsafe schemes, `//host`, and an empty or `/` value before a slash |
| `escapePath(value: any): string` | Later URL parts and `url(#…)` ids, percent-encoded, never empty |
| `escapeCss(value: any): string` | Text in `style` and colour attributes: `#` and letters or digits, or letters, digits, `-`, `.` and `%`. It throws for anything else. Without it such a slot is `KS_SIGNATURE`. Numbers do not need it. `kscript/view` also accepts gradients of those |
| `escapeAsset(value: any): string` | One file name in a `script src` or stylesheet address. It throws for a folder, `..` or `%`. Without it such a slot is `KS_SIGNATURE` |
| `page(self: Page, head: Html, body: Html): Html` | The document of a `<k:page>`. `Page` is the library's own type. `head` is the markup inside the author's `<head>`, and `body` the whole `<body>`. Without it, or with another signature, `<k:page>` is `KS_SIGNATURE` |

Errors are `KS_VIEW` unless a row says otherwise. Every tag, comment, block, `svg` and raw text element must be closed. Limits: 32 nested blocks, 1 KiB per expression, 4096 slots and directives, 1 MiB of source and of output. A routes or `handleHtml` handler may return `view.Html`. Views and sealed types are part of the language in every build. Component blocks still need a `host` build: they lower separately. [`tests/view_html.rs`](../tests/view_html.rs) covers both backends.

### Named builders

In a [named environment](packages.md#named-run-environments), the imported alias precedes the name, for example `environment local(default)`. The library exports `block(name: string, parent: map)` returning a public interface. The private `build` function takes that interface and returns the updated setup. The compiler can infer its return type from the contract. Inside the builder, `Setup` and exported constants such as `Mailpit` come from the imported library. A child receives its parent's finished setup. Only the selected target supplies the final command result.

A top-level named block can list its steps instead of declaring `build`. Each step is a call to a library export whose first parameter is the block interface, applied in order. `environment local(default) { run(as: site) provide([mailpit]) }` compiles to the same builder as `fn build(setup: Setup) => setup->run(as: site)->provide([mailpit])`. This applies only when the imported library has the builder `block(name: string, parent: map)`. The header accepts `default` and `extends: name` once each. A step cannot take a body, children or `->` modifiers. Write `fn build` for local bindings and use a top-level function for shared values. The [command tests](../tests/commands.rs) compare the lists, plans and locks of both forms. This is the F1 experiment of elegant blocks.

### Doc comments and attributes

`///` lines above a declaration are Markdown documentation. A closed set of attributes can follow them. There are no user-defined attributes and no macros. This is F19, decided by the user on 17 December. `@cases` and `@only` for tests were added on 25 December.

```kscript
/// Adds one to a number.
/// - x: the number to increase
@example {
    assert(lib.inc(1) == 2)
}
export fn inc(x: int): int => x + 1

@deprecated(use: inc)
export fn plusOne(x: int): int => x + 1
```

| Attribute | Meaning | Check |
| --- | --- | --- |
| `@example { … }`, `@example("title") { … }` | Code written as a consumer would, with the declaring file imported under its package name. It may `import` and `assert` | `kscript test` runs each one. In a library, an example resolves imports as the library's source does: its own package, the libraries it declares and what those declare, from the nearest enclosing project that lists them. Other libraries in that project stay denied. An example has no host access and needs no lock |
| `@deprecated`, `@deprecated(use: name)` | Use sites warn `KS_DEPRECATED` and carry `use` for the quick fix. `check --fix` writes it only for a call, `old(…)` in the same file or `alias.old(…)`, of a function whose whole body passes its parameters on to the new one, where both take and give the same, neither has a guard or an add-on, and the new one does not come back to the old. Everything else stays a suggestion | `use:` must resolve, else `KS_DOC_LINK` |
| `@see(name, …)` | Cross-links | Each name must resolve, else `KS_DOC_LINK` |
| `@category("Routing")` | Docs grouping | One string |
| `@experimental` | Use sites report `KS_EXPERIMENTAL` as information | No arguments |
| `@internal` | Exported but left out of docs and completion | Exports only |
| `@throws(Kind, …)` | Documented failures of a function | A direct `throw` of an unlisted type is `KS_THROWS` (warning). Callees are not traced |
| `@cases(rows)` | [One test for each row](testing.md#set-up-make-a-table-skip) that `rows()` gives | Functions only, one name |
| `@only` | Run [only the marked tests](testing.md#set-up-make-a-table-skip) | Functions only, no arguments |

| Rule | Detail |
| --- | --- |
| Where | Functions, `const`, `type`, `interface`, `enum`, exported named blocks, and the fields of an interface or members of an enum (`///` plus `@deprecated`, `@see`, `@experimental`, `@internal`). Block fields in `model` and similar blocks take `///` only |
| Parameters | `- name: text` lines in a function's doc. A name that is not a parameter is `KS_DOC` |
| Errors | An unknown attribute, or attributes with no declaration after them, is `KS_ATTRIBUTE` from the parser. A wrong target, bad arguments, a duplicate (only `@example` and `@see` repeat) or `@internal` without `export` is `KS_DOC` |
| Not written | There is no `@since`. The docs command computes it from release history. Grants, signatures and results also come from the compiler |
| Production | The parser checks the syntax and drops the data. Nothing reaches the image or VM. `kscript check` tells the mistakes in every build. Warnings, `describe`, hover and `kscript test` examples need a developer build |
| Older libraries | A plain `//` run above an export still documents it when no `///` is present |

`kscript describe FILE` adds a `docs` list: per symbol `docs`, `examples[{title, code}]`, and when present `deprecated{use}`, `see`, `category`, `experimental`, `internal`, `throws`, `parameters[{name, docs}]` and `members`. Hover shows the deprecation, the text and the first example. Signature help shows parameter docs, completion marks deprecated names, and a quick fix replaces a flagged local use with the `use:` name.

### Named children and a program index

A library can name its children and let the compiler collect the names across the whole program. It exports `enum RouteName { unnamed }`, `modifyName(self: S, name: RouteName): S`, `index(): map => {}` and a function whose first parameter is `RouteName` and whose last is `values: map`. The compiler binds the modifier like `->use(...)`, and it replaces the placeholder members and the empty `index()` with what it finds in the entry's module graph, so no library code runs.

```kscript fragment
routes {
    get("/books/:id", show)->name(bookPage)
    group("/admin") { get("/books", manage)->name(adminBooks) }
}
echo routes.url(bookPage, id: 7)     // /books/7
```

| Rule | Detail |
| --- | --- |
| Names | A bare word in `->name(word)`. Each becomes a member of the library's enum, so any module in the program can write `routes.url(bookPage, ...)` with completion |
| Index | `index()` returns `{word: {call, args}}`. `args` holds the literal arguments of each enclosing `group` and then the child. A non-literal argument reports `KS_ROUTE_NAME` at the name. A repeated word reports `KS_DUPLICATE` |
| Calls | Labels the function does not declare become its `values` map: `url(bookPage, id: 7)` is `url(bookPage, values: {id: 7})`. Passing both reports `KS_ARGUMENT`. A `self` method whose first parameter after `self` is the enum follows the same rule, such as `ctx->redirect(bookPage, id: 7)`. A label the function declares, such as `status:`, is never a path value |
| Checks | An unknown word is `KS_NAME`. With a literal word, a `:param` segment missing from the labels or a literal `values` map is `KS_ROUTE_PARAM`. A `values` held in a variable is checked when the call runs |
| Limits | At most 256 names. Extra labels are evaluated after the declared arguments, so side effects can run in a different order than written |
| Editor | Completion reads the same graph without running the library. In a module the entry imports, the editor links through that entry |

The [tests](../tests/named_routes.rs) cover both backends, diagnostics with spans and offline completion.

### Blocks of a generic type

A fenced block labelled with a library's alias is read by that library's `docblock`. Given where `alias.Name<Node, Edge>` is written, such as a variable or a parameter, its nodes and edges are also checked and converted to those types:

````text
let roads: graph.Graph<City, Road> = ```graph
London -- Bath (115)
```
````

The library takes part by exporting two ordinary functions, `docblockParts(parsed): list`, which gives the nodes and the edges, and `docblockOf(parsed, nodes: list<N>, edges: list<E>)`, which builds the typed value. Both take what `docblock` gives, and `docblockOf` declares `alias.Name<N, E>`, its own two type variables in order, as its result (`KS_SIGNATURE`). The whole result is then checked against the wanted type, as after any call of a generic function. The checks are those a parsed value gets: an unknown key is dropped, text never becomes a number, and every field of the edge type must be there, a default or a `?` included.

`kscript check` reports a node or edge that fails on its own line. It reads the plain graph spellings `a -- b (2): name value, flag`, with names and values written bare or in quotes without a backslash. Any other line, and rules that run code (`tidy:`, `check:`), are checked when the program runs. Completion offers the members of `Node` where a node goes and the fields of `Edge` where the name of a value goes. Only a block written at that place is converted, not one kept in a variable first.

### Rules for the lines of a block

A library can say what the lines of its fenced block look like, so that `kscript check` and the editor report a mistake before the block is read. The rules are data: the text that a private function `docblockLines` beside `docblock` returns as a fence. It is read from the source and never called:

````text
fn docblockLines(): string => ```text
! An edge needs a node on each side /\s*\w+\s*->\s*/
one-way /\s*\w+\s*->\s*\w+/
two-way /\s*\w+\s*--\s*\w+/
```
````

Each rule is a line: words, a space and a pattern. Each line of a block is matched whole against the patterns in turn, and the first that matches decides. Words after `!` are a problem, reported with the line number (`KS_BAD_BLOCK`). Lines of two different kinds in one block are reported too. A line that no rule matches is left alone, so the rules need not cover everything. They cannot see across lines beyond the kind, such as a name used twice. The first 16 rows count, whether or not each is a rule. A line over 4,096 bytes is not tried, and one check spends a limited amount of work on all its blocks together; what is past it is left to the library.

## Stylesheets: `kscript css`

A `.ks.css` or `.ks.scss` file is CSS or Sass with `{$name}` slots. `kscript css` fills them from `--var` and writes `theme.css` or `theme.scss`.

```css
:root { {$theme} }
.button { color: {$brand}; padding: {$pad}; }
.p-{$size} { margin: calc({$pad} / 2); }
@media {$md} { .grid { display: grid; } }
```

```sh
kscript css styles --out public/css \
  --var theme.color.primary=#3355ff --var brand=#3355ff --var pad=12px \
  --var size=4 --var 'md=(min-width: 768px)'
```

With no file or folder the command searches the current folder. A search skips `node_modules`, `.git`, linked folders and files whose names start with `_`. It is a developer tool, installed as `kscript-css` beside the CLI, and refuses `--env prod`. It runs no code and reads no file but the stylesheets.

| Slot | Value from `--var` |
| --- | --- |
| Property value | Colours, words, numbers with units, lists, quoted font names, and `var`, `calc`, `clamp`, `min`, `max`, `rgb`, `rgba`, `hsl`, `hsla` and gradients |
| Alone in a rule, `{$theme}` | Every `theme.a.b=value`, written as `--a-b: value;` |
| After `.`, `-` or `_` in a selector, such as `.p-{$n}` or `#top-{$n}`, or in an `@keyframes` name | A name. `#{$n}` is always Sass, never a slot |
| In a property name after `--` | A name |
| In an `@media` or `@container` prelude | `(min-width: Npx)` or `(max-width: Npx)`, joined with `and` |

`{$vars.name}` is the same slot as `{$name}`. A slot in a string, comment, `url()` or Sass `#{...}`, in another at-rule, or anywhere else is an error, as is a slot without a value. An error writes nothing. Every other brace is left as written, including Sass `#{$var}`. [What is checked](security.md#stylesheet-values).

Differences from the C# `kscript css`: values come only from `--var`; an [expression](stylesheets.md#calculate-and-choose) calculates or chooses in a slot; there are no helpers or `<let>`, `<if>` and `<for>` tags (using one is an error); `make css`, `@stylesheet()` and compiling in `serve` are not provided.

## Reading text blocks

Install `kscript/csv` and `kscript/convert` with `kscript lib add`. The fence label describes the text. Calling `convert` parses it using the format you select. This [runnable example](../examples/convert/main.kscript) reads settings, prices and an order.

````kscript fragment
import "kscript/convert" as formats

let settings = ```yaml
theme: dark
size: 12
services:
  - name: web
    ports:
      - 8080
      - 8443
  - name: cache
    enabled: true
```
let config = settings->convert(from: yaml)
echo config.size
echo config.services[0].ports
echo config.services[1].enabled

let prices = ```csv
fruit,price
apple,3
plum,5
```
echo prices->convert(from: csv)[0].fruit
echo prices->convert(from: csv, not header)[0]
````

The YAML example prints `12`, `[8080, 8443]` and `true`. It reads the first service’s ports and the second service’s enabled flag. Indent child maps and sequences with spaces, starting the root at column one. The converter supports up to 32 levels of nesting. Use block sequences as shown above. Inline collections, anchors and multiline scalars are unsupported.

The CSV example prints `apple` and `[fruit, price]`. CSV uses a header by default. Inputs are bounded to 8,192 characters. A malformed JSON value can be handled with `catch Json as err`. A fence remains literal even when it contains braces or quotes.

## Package-defined docblocks

A direct import alias selects the handler for a matching fence. Here the ordinary library export `export fn docblock(source: string): int => source.length` receives the raw body.

````kscript fragment
import "./measure.kscript" as measure
let count = ```measure
hello
```
echo count
````

The result is 5. A handler must be public, take exactly one required string and declare its return type. The compiler checks its signature and lowers the fence to a normal call. The body stays data even when it contains braces or backslashes. Checking code never executes the handler. Without a matching handler the fence is raw text. A matching private or malformed declaration produces a diagnostic. See the [executable example](../examples/bench/blocks/main.kscript).

## Public library types

A library can export a typed constant, a refinement, a string-backed enum or a structural interface. Use the import alias to qualify types and enum members. The [HTTP package](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-http/src/index.kscript) exports `StatusCode`, `Method` and `Request`.

```kscript
import "kscript/http" as http

fn status(request: http.Request): http.StatusCode {
    if request.method == http.Method.GET => return http.ok
    return http.methodNotAllowed
}
```

In the compiler preview, `export const badRequest: StatusCode = 400` exposes `http.badRequest` as a value. A declaration can use a boolean, integer (including a negative integer), floating point or string literal, or a visible enum member. An explicit type can refine the underlying value. Native constants such as `export const queue: slug = "reading-plan"` are checked even when unused. The same typed value is available to field access and default arguments. Calls, interpolation, containers and module initializers are rejected. The compiler checks the declaration even if unused and inlines referenced values. A local `const` retains its ordinary scope and expression rules. A function can see module declarations such as `export const` and a top-level `const` with a scalar literal value. It cannot capture any other binding from the top-level script body.

A declared field must be present even when its value may be null, unless it is declared optional: `interface Reply { status: int, location?: string }`. A literal or input may omit an optional field, or give `null`. The checked value stays without the field, and `r.location` has type `string?` and reads `null` when absent (`r.location ?? "/"`). A given optional field keeps its declared type, which a failed check reports as `expected`. The interface description lists optional fields under `optional`. Only interface fields can be optional. A checked value holds [only its declared fields](#declared-fields-only). Known literals are checked at compile time. Dynamic maps are checked at typed boundaries on the VM and in standalone applications. Nested checks stop at depth 48. User-defined types can be nullable. A named [union](#unions-of-structs) joins structs. An inline union of user-defined types remains unsupported.

An exported function can declare a required first parameter such as `self: Setup` for arrow calls. A named receiver matches its defining declaration across aliases. A different package declaring its own `Setup` does not receive those methods. Built-in method conflicts still need an explicit qualified function call. Project completion follows the same visibility and graph lock rules. The [contract tests](../tests/contracts.rs) and [method tests](../tests/extensions.rs) exercise both backends.
