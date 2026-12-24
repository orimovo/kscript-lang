# Declaring types and validation

Declare your own types so bad values are refused where they arrive. Use `type` for rules on one value, `struct` for records and `enum` for a fixed set of choices. Built-in types such as `email` and `money` are in [native types](native-types.md).

```kscript
type Seats with [int] { min: 1, max: 100 }
enum Plan { free, paid }
struct Order { buyer: email, seats: Seats, plan: Plan }

let order = Order(buyer: "Joan@Example.COM", seats: 3, plan: paid)
echo order.buyer.domain     // example.com
```

A literal that breaks a rule fails `kscript check`. Data that arrives while the program runs is checked at the typed `let`, parameter or result that receives it.

```kscript error
type Seats with [int] { min: 1, max: 100 }
let seats: Seats = 0
```

## Rules on one value

A `type` builds on `int`, `string` or `handle`.

| Rule | Meaning |
| --- | --- |
| `min`, `max` | Size of a number, or length of text |
| `oneOf`, `not` | Allowed or refused values. Use one of the two |
| `trim`, `lower`, `upper` | Text is changed before it is checked |
| `pattern: '...'` | The whole text must match. Use single quotes |

```kscript
type Postcode with [string] { trim, upper, pattern: '[A-Z]{1,2}[0-9][A-Z0-9]? ?[0-9][A-Z]{2}' }

let code: Postcode = " sw1a 1aa "
echo code     // SW1A 1AA
```

Patterns are a small, safe subset of regular expressions. See [native refinements](native-types.md#declare-a-native-refinement-today).

## Records

A `struct` names its fields. `?` makes a field optional and `=` gives a default. It may have methods, and rules on a field.

```kscript
struct Signup {
    name: string with { min: 2, max: 50, trim }
    age: int with { min: 18 }
    note?: string
    newsletter: bool = false
    fn greet(): string => "Hello {this.name}"
}

let signup = Signup(name: " Joan ", age: 30)
echo signup->greet()     // Hello Joan
echo signup.newsletter   // false

let same: Signup = {name: "Joan", age: 30}
echo same.newsletter     // false
```

Both forms may leave out a field that has a default. Data from outside may not.

A record is checked by shape. Extra keys in data are dropped. An unknown key in a map literal is `KS_FIELD`. See [declared fields](language.md#declared-fields-only). `interface` still works as another spelling of `struct`.

## Check input you do not trust

Add `catch Type` to a typed `let`. It lists every failing field, so one reply can report them all.

```kscript
struct Signup {
    name: string with { min: 2 }
    age: int with { min: 18 }
}

fn report(error: map) {
    for field in error.errors { echo "{field.path}: {field.code}" }
    return null
}

let input = '{"name": "J", "age": 3}'->parseJson()
let signup: Signup? = input catch Type => report(err)
```

This prints `age: KS_REFINEMENT` and `name: KS_REFINEMENT`. Each error has `code`, `path` and `expected`, and a broken rule also has `rule`. They never include the input. To say it in your own words, write `min: 3, "Use at least 3 characters"`: see [say what is wrong](native-types.md#say-what-is-wrong). Without a `catch`, the first failure stops the program. Text is not turned into numbers: `"12"` for an `int` field is `KS_TYPE`.

The codes you will see most:

| Code | Meaning |
| --- | --- |
| `KS_TYPE` | Wrong kind of value |
| `KS_FIELD` | Missing or unknown field |
| `KS_REFINEMENT` | A rule was broken |
| `KS_ENUM` | Not a member of the enum |

Run `kscript explain KS_REFINEMENT` for help on any code. More on [catching typed failures](language.md#catchable-typed-boundary).

## Rules across fields

Use `rule` when one field depends on another.

```kscript
struct Unit {
    health: string
    port: int with { min: 0 }
    rule health == "" or port > 0
}
echo Unit(health: "/up", port: 80).port
```

When the required fields depend on the case, use `rule match`. It must cover every case, or `check` reports `KS_MATCH`.

```kscript
enum Method { card, cash }
struct Payment {
    method: Method
    zip?: string
    rule match (method) {
        where method == "card" => [zip]
        any => []
    }
}
echo Payment(method: card, zip: "90210").zip
```

See [cross-field rules](language.md#cross-field-rules).

## Choices and unions

An enum is a closed list. A variant can carry data. A `match` must cover every variant.

```kscript
struct Issue { id: int, title: string }
enum Lookup { found(issue: Issue), missing }

fn title(result: Lookup): string => match result {
    Lookup.found(issue) => issue.title
    Lookup.missing => "No issue"
}
echo title(Lookup.found(issue: {id: 1, title: "Hi"}))
```

A union is one of several structs. A literal field lets untyped data pick the right one.

```kscript
struct Card { kind: "card", last4: string }
struct Cash { kind: "cash" }
type Payment = Card | Cash

fn describe(p: Payment): string => match p {
    Card => "Card {p.last4}"
    Cash => "Cash"
}
let paid: Payment = '{"kind": "card", "last4": "4242"}'->parseJson()
echo describe(paid)     // Card 4242
```

See [tagged enums](language.md#tagged-enums) and [unions of structs](language.md#unions-of-structs).

## Protect fields

| Mark | Effect |
| --- | --- |
| `password: hidden string` | Printed as `<hidden>` and left out of JSON. Read it with `->reveal()` |
| `balance: private set int = 0` | Others can read it. Only the declaring file sets it |
| `secret?: private string` | Other files cannot read or set it |
| `type Html with [string]` declared `sealed` | Only the declaring module can create one |

```kscript
struct User { name: string, password: hidden string }
let user: User = {name: "ann", password: "secret phrase"}
echo user->toJson()     // {"name":"ann"}
```

These stop accidental leaks. They are not access control. See [hidden fields](language.md#hidden-fields), [private fields](language.md#private-fields) and [sealed types](native-types.md#sealed-types).

## Share and reuse

`export` a type to use it from another file. To reuse fields, write `with [A]` to compose a whole record, or `field from Type` to take one field with its rules. See [derived fields](language.md#derived-fields-and-nested-structs).

```kscript
struct User { id: int, name: string with { min: 2 }, token?: hidden string }
struct PublicUser { id from User, name from User }

let user = User(id: 1, name: "Ann", token: "t")
echo user->toJson(PublicUser)     // {"id":1,"name":"Ann"}
```

Generic records such as `struct Page<T>` are covered in [generic records](language.md#generic-records).

## Not available

You cannot write your own validation function for a type, define operators for your types, add literals without quotes, or make `date`, `url` or `decimal` values. Use rules and functions that return your type.
