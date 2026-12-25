# Language implementation plan

This proposal revises [records and calls](../docs/language.md) for [milestone 1](../docs/roadmap.md) and carries the same contracts through execution. The examples describe proposed syntax. Each builds on the issue tracker or shows an alternative declaration. Today `interface` declares concrete records, `function` loses the signature and every `match` requires a final wildcard.

Start with record boundaries and refinements. Add callable signatures before behaviour, resolve composition before checking conformance, then add generics. Typed errors can proceed after records. Land tagged values and coverage checking together.

Paths starting with `libraries/` refer to kscript-libraries. Other paths refer to kscript-lang. Use the existing issue tracker in `examples/issues/` and `tests/issues.rs` for the integrated example. Keep implementation and release work separate from this plan.

## 1. Concrete records

```text
struct Issue { id: int, title: string, closed: bool }
let issue = Issue(id: 7, title: "Broken link", closed: false)
```

Use `struct` for stored fields, optional fields, defaults and methods with bodies. Retain named construction, typed structural literals, dot reads, arrow calls and `this`. A method belongs to its declared receiver. Keep data compatibility and the existing restrictions on substituting records with methods. No inheritance or classes.

Split declaration kinds in `src/syntax.rs`, descriptors in `src/compiler.rs` and generated models in `src/modules.rs`. First accept both concrete spellings. Offer a declaration fix for old field or method-body interfaces, including exported and composed records. Migrate `Policy` in `examples/issues/packages/issues/src/policy.kscript` and `Store` and `Entry` in `libraries/kscript-cache/src/index.kscript`. Review ambiguous empty declarations manually. Retire the old spelling only after catalogue consumers migrate.

**Accept** in `tests/records.rs` when constructors and literals produce identical fields across imports, missing `closed` reports `KS_FIELD` and duplicate fields fail at the second declaration.

## 2. Projection and defaults

```text
struct Summary { title: string, closed: bool = false }
let summary = Summary(title: "Broken link")
let publicIssue: Summary = issue
// Invalid source literal. The compiler highlights clsoed.
let typo: Summary = {title: "Broken link", clsoed: true}
```

Keep construction, validation and projection distinct. Share one field checker with an explicit mode for the root and each nested boundary.

| Input | Missing field | Extra field |
| --- | --- | --- |
| Named constructor | Evaluate a declared default once in its defining scope, otherwise allow an optional field or reject | Reject at the label |
| Direct source literal against a known record | Require every non-optional field, even one with a constructor default | Reject at the key with a spelling suggestion |
| Already typed record assigned to a narrower shape | Validate required fields without adding defaults | Copy only declared fields, preserving the source |
| Dynamic map or external JSON | Validate required fields without adding defaults | Preserve existing projection by default. Add explicit strict decoding for requests, rejecting unknown keys at any depth |

Keep absent distinct from explicit null. Preserve today's optional-field null rules. Never run a default for supplied null. Preserve hidden and sealed restrictions through nested fields, lists, results and recovery. Never serialize discarded keys. A typed literal spread with unknown keys needs a checked runtime boundary.

Reproduce the [two baseline cases](../SCRATCHPAD.md) before editing. Replace the literal whitelist in `src/compiler.rs` with references to the defining module's checked default expression. Include float, negative, refined and imported constants. Reject a default that cannot be resolved at declaration time instead of converting the argument to required. Keep default evaluation at construction time. If a source literal intentionally discarded keys, construct a narrower literal or bind the wider value to its actual record first. Review publicly consumed JSON before opting into strict decoding.

Trace defaults from `src/compiler.rs` through `src/vm.rs` and the standalone runtime. First reproduce any divergence in `tests/declared_fields.rs` and `tests/boundary.rs`. Retain explicit library defaults until parity holds. Exercise missing, null and extra request fields against the typed input example in `libraries/kscript-web/README.md`.

**Accept** when construction supplies false, narrowing drops id, explicit true survives and the typo fails before execution. Check that a literal missing closed fails separately and both backends report the same nested path. Check JSON, state and SQL projections.

## 3. Single-value refinements

```text
type IssueId with [int] { min: 1 }
let id: IssueId = issue.id
```

Keep `type` for constraints on one underlying value. Preserve native operations and text compatibility. Check dynamic values before use and recheck results when crossing back into a refined slot. Never implicitly parse numeric strings. Keep sealed creation local.

Retain the rules in `src/refinement.rs` and distinguish record renames from valid refinements in `src/syntax.rs`. Leave `Capacity` in `libraries/kscript-cache/src/index.kscript` unchanged while migrating its containing struct.

**Accept** in `tests/refinements.rs` and `libraries/kscript-cache/src/cache.test.kscript` when 1 succeeds, 0 fails the minimum, text fails the integer check and typed recovery preserves the field path without exposing input.

### Native values and library boundaries

Before adding a built-in, implement a library prototype and document its canonical text, equality, hashing, ordering, JSON, invalid input and resource bounds. Promote only semantics that need compiler support across packages. Register each accepted type once in the [native descriptor model](../docs/native-types.md#one-declaration-for-every-consumer). Exercise `src/domain.rs`, `src/values.rs`, compiler folding, `tests/native.rs`, descriptions and editor completion together.

| Value | Compiler work | Package work and regression |
| --- | --- | --- |
| Money and exact decimal | Retain currency tags. Prototype bounded base-10 arithmetic with explicit rounding on division, checked overflow and no implicit float mixing | Round-trip through `kscript/json` and `kscript/sql` without a binary float. Test a midpoint, negative values, mismatched currencies and a sum over a typed empty list |
| Civil date, instant and duration | Keep a calendar day distinct from an instant. Require a unit on durations. Specify precision and canonical offset handling | Reuse `kscript/calendar` for arithmetic. Keep time-zone databases in packages and pin their version. Test leap days, ambiguous and missing local times and offset round trips |
| URL, domain, IP and path | Preserve IP and CIDR checks. Specify URL parsing separately from permission to use a destination. A checked path conveys no authority | Compare `kscript/view`, `kscript/http` and `kscript/io` around relative URLs, invalid schemes and platform paths. Repeat grant checks after resolution |
| Identifiers, text and secrets | Preserve refinement identity and hidden fields. Exercise sealed values across callbacks, lists, composition and narrowing | Check logs, generated docs, state, database mapping and errors for leakage. Keep provider-specific formats and credentials in packages |

Proposed conversions for a pure fixture:

```text
let tax: decimal = "0.20"
let due: date = "2028-02-29"
let receipt: url = "https://example.test/invoices/7"
```

Review conversion conflicts against existing text compatibility. Reject an invalid leap day and a malformed decimal at the same span in folded and dynamic cases. Migrate existing calendar or string wrappers only after differential fixtures agree. Introduce new types separately so size and execution regressions can be attributed.

## 4. Typed functions

```text
fn select(issue: Issue, keep: fn(Issue): bool): bool => keep(issue)
echo select(issue, fn(i: Issue) => not i.closed)
```

Built (step 03): the [signature rules](../docs/language.md#typed-function-types). Require identical parameter count and types and an assignable result. Infer lambda parameters from the slot. Omitted results mean `any`. Check dynamic callable parameters on entry and results on each call. Preserve grant checks.

Carry signatures through `src/syntax.rs`, `src/compiler/closures.rs` and `src/compiler/arguments.rs`. Retain `function` for dynamic callers. Migrate predicates in `libraries/kscript-collections/src/index.kscript` once item types can be expressed.

**Accept** when the example returns true, static arity and result mistakes fail at the callback, a dynamic wrong result raises `KS_TYPE` and completion knows `i.closed`. Cover captured and imported functions.

## 5. Explicit composition dependencies

```text
struct Label {
    requires title: string
    fn label(): string => this.title
}
struct Ticket with [Label] { title: string }
```

Make a composed method's receiver dependencies explicit. A requirement contributes no storage. Resolve imported and nested contributors in dependency order and require an exact field or method signature on the final receiver. An unsatisfied contributor cannot be constructed alone. Keep lexical helper lookup, own method precedence, duplicate checks and cycle and size limits.

Replace implicit reads of host fields in `tests/records.rs` with requirements. Resolve them in `src/compiler.rs` and carry flattened fields and defaults through model generation in `src/modules.rs`. Add a composition fixture beside `Store` in `libraries/kscript-cache/src/cache.test.kscript` requiring its capacity.

**Accept** when the label reads the host title, a missing or incompatible dependency points to both declarations, a cycle fails and each inherited field reaches the model hook once.

## 6. Implicit behavioural interfaces

```text
interface Labelled { fn label(): string }
fn caption(item: Labelled): string => item->label()
echo caption(Ticket(title: "Broken link"))
```

Reserve `interface` for bodyless method signatures. Match visible receiver methods implicitly after composition, including names, argument labels, optionality, types and results. Exclude unrelated extensions. Expose only required methods. Preserve the concrete receiver behind a checked dispatch table. Reject plain maps, fabricated method slots and implicit serialization of the hidden receiver.

Bind signatures in `src/compiler.rs` and dispatch in `src/vm.rs`. Keep callback records usable. Trial a real and fake reader in `libraries/kscript-cache/src/cache.test.kscript` using struct methods wrapping existing lookup calls.

Built (step 05): the [contract rules](../docs/language.md#behaviour-contracts). A bodyless `interface` holds only signatures and a struct meets it by shape. The compiler wraps the struct in a table of function values, so dispatch needs no VM change and cannot add rights. Not built: a list of a contract and optional parameters.

**Accept** in `tests/records.rs` when both implementations dispatch correctly through an imported contract, wrong signatures fail before execution and an undeclared method is inaccessible. Confirm dispatch cannot bypass grants.

## 7. Generics

```text
struct Page<T> { items: list<T> }
fn name<T: Labelled>(item: T): string => item->label()
fn find<T>(self: list<T>, test: fn(T): bool): T?
```

Extend existing function inference to parameterized records and nested signatures. Substitute invariant arguments through fields, calls and returns. Check bodies against bounds. Diagnose conflicting substitutions. Require explicit arguments for unresolved record construction and preserve existing unbound function behaviour.

Extend `src/compiler.rs` and `src/compiler/arguments.rs`. Migrate `find` in `libraries/kscript-collections/src/index.kscript` with its existing null-on-miss behaviour.

Built (step 05): callback parameters naming a type variable take the type earlier arguments fixed, and `self: list<T>` extensions apply to typed lists ([rules](../docs/language.md#lists-and-generic-functions)). Decided (step 05 part 2, 21 December): generic records. Type arguments are written only in type positions (`let page: Page<Issue> = ...`, fields, parameters, results, `list<Page<Issue>>`). A constructor is always `Page(...)`, and the slot or the arguments fix `T`; nothing fixing it is `KS_TYPE`. There is no turbofish and no new token. A second ordering comparison (`a < b > c`) is `KS_SYNTAX`, since a `bool` is never ordered and the chain never worked; this keeps `Page<Issue>(x)` from reading as a comparison and leaves typed route literals (`/x/:y<z>`) untouched. Each instance is an ordinary record rule with `T` filled in, keyed by (declaration, argument kinds) so one module graph has one ID per spelling; methods and the constructor compile once with `T` erased to `any`, like generic functions. Instances are invariant (`Page<Issue>` into `Page<Summary>` is `KS_TYPE`), at most 256 per declaration (`KS_LIMIT`), and a declaration naming itself with other arguments is `KS_TYPE`. No new error codes. Deferred: explicit arguments in expressions, bounds on struct parameters, generic contracts, generic `type` and aliases, `map<K, V>`, `with [Box<T>]` and composing an instance, `requires` naming `T`, generic models, `json` mapping on a bare generic, optional, union or function type arguments, function-typed fields that name `T`, and inferring a callback's result variable.

Built (24 December), kept after a look at the alternatives (25 December): `fn read<T>(text: string, fallback: T): T catch fallback`. Type variables are erased, so only the call can check a result and give the argument back.

**Accept** in `tests/generics.rs` and `libraries/kscript-collections/src/collections.test.kscript` when searching a typed issue page yields `Issue?`, an unrelated predicate fails and malformed nested items fail at the boundary.

## 8. Errors

```text
error MissingIssue { id: IssueId }
throw MissingIssue "Issue missing" { id: id }
```

Declare checked payloads on existing named exceptions. Preserve message, cause, typed catch, rethrow and finally. Bind declared fields in a matching handler. Keep fatal resource and permission failures outside recovery. Avoid requiring failure annotations on every function.

Extend `src/compiler/exceptions.rs` and `src/vm.rs`. Keep legacy throws valid. Pilot a declaration for `CacheError` in `libraries/kscript-cache/src/index.kscript` without breaking existing catches.

Built (step 06c, 21 December): `error Name { field: Type }` lowers to a record (`type`, `message`, optional `cause`, the fields) flagged `error`, so the rule, opcodes and images are unchanged. `throw Name "m" { f: v }` and `throw Name(message: "m", f: v)` compile the map against that record (missing, undeclared and mistyped fields fail at the throw), and a single-name `catch Name as e` or `expr catch Name =>` checks the failure against it at handler entry before typing the binding; `alias.Name` works in both. A forged map is fatal there, so a payload never trusts a claimed `type`; a tagged enum field needs a constructed or decoded variant. Not built: the `CacheError` pilot, `@throws` for declared errors, optional payload fields and a distinct identity for same-named errors from different modules. Accept tests: `tests/typed_errors.rs`.

**Accept** in `tests/methods.rs` and `tests/boundary.rs` when invalid payloads fail, a handler can read the refined ID, unrelated errors propagate and cleanup runs once even on rethrow.

## 9. Tagged unions and exhaustive match

```text
enum Lookup { found(issue: Issue), missing }
let result: Lookup = Lookup.found(issue: issue)
let title = match result {
    Lookup.found(item) => item.title
    Lookup.missing => "No issue"
}
```

Extend the existing enum grammar for tagged unions. Preserve string-backed enums and their wire representation. Require explicit codecs for payload variants. Bind closed variants to their declaring enum. Check payloads at construction and bind them only inside the selected arm. Reject forged maps. Evaluate the subject once and join arm result types. Require all variants or a final wildcard for closed unions and enums. Use nullable values for ordinary absence, tagged results for expected alternatives and exceptions for exceptional failures. Keep the wildcard for open inputs. Reject duplicate and unreachable arms. Guards alone cannot cover a variant.

Extend `src/syntax.rs`, `src/compiler.rs` and `src/vm.rs`. Trial explicit hit and miss values in `libraries/kscript-cache/src/cache.test.kscript` behind the nullable public lookup. Migrate wildcard arms only where coverage is proven.

Built (step 06 part a, 21 December): tagged enums without coverage checks ([rules](../docs/language.md#tagged-enums)). A variant `name(field: Type, ...)` lowers to a hidden record `Enum#name` holding `#tag` and the payload; the enum is one rule (`base` `tagged`) mapping each variant to its record, so images and standalone builds carry no new rule fields. A `match` still needs a final `_`. **Gate 06a-codec (21 December, built):** a variant is a map with a runtime constructed mark that lives in the shared object (so `Val`, rules and images are unchanged). Only construction (`Op::Refine` on the variant record) or `Enum.decode(x)` (a `Boundary` with a `%` prefix, like `~`) sets it. Every implicit check, including nested ones and an `any` match subject, rejects an unmarked `#tag` map with `KS_TYPE`. A typed body decodes nested enums. `==` compares the mark, and any write clears it ([security](../docs/security.md#tagged-enums-unmarked-data-is-rejected)). Deferred: nominal enum identity, a renamed wire tag key (step 16 `json Name for Auth`), model `Parse` decode (step 19). Not built: rename of an arm binding and the `kscript-cache` trial.

Built (step 06b, 21 December): coverage checks ([rules](../docs/language.md#a-match-covers-every-variant)). `E::Match` keeps its `_` arm as an `Option` with the byte of the `_`. A `match` over a string-backed or tagged enum, or an `any` subject checked as one, names every variant or ends with `_`; a missing variant or an uncovered null (`Auth?`) is `KS_MATCH` at the closing `}` with `missing` and `arms`, a repeated arm and a `_` after full coverage are `KS_UNREACHABLE` (new codes, no other behaviour change), and an open subject without `_` stays `KS_SYNTAX`. There is no guard syntax, so nothing to check there. The last arm of a closed match compiles without a test, so no opcode is added and the code is the same on the VM and standalone. The LSP quick fix `Add the missing match arms` inserts `arm => null` lines (LF or CRLF) or `, arm => null` on a one-line match, and completion at an arm start offers the unnamed arms. Not built: arm completion for a subject that is not a plain name, and rewriting libraries (none matched an enum).

**Accept** in `tests/language.rs` when both cases run, an added variant names the missing arm at the closing brace, completion offers that arm and unselected branches have no effects.

### Methods and generics on enums

Approved by the owner on 24 December (step 28). Not built: both are `KS_SYNTAX` today. Proposed spelling:

```text
enum Outcome<T> {
    ok(value: T), failed(reason: string)

    fn succeeded(): bool => match this {
        Outcome.ok(any) => true
        Outcome.failed(any) => false
    }
}

let saved: Outcome<int> = Outcome.ok(value: 7)
echo saved->succeeded()
```

| Change | Rule |
| --- | --- |
| Methods | Follow struct methods: `fn` in the body after the variants, `this`, called with `->`. String-backed enums get them too and keep their wire form. A method is not data: `toJson`, `==` and `decode` ignore it |
| Generics | Follow [generic records](#7-generics): type arguments only in type positions, invariant, at most 256 instances. A constructor takes `T` from the slot or its payload, and nothing fixing it is `KS_TYPE` |
| Boundaries | A generic variant needs the same constructed mark as any other. Decoding checks payloads against the filled-in type |
| Out of scope | Match guards and nested patterns |

Ship methods first. The compiler change needs an independent security review, and both wait until the `kscript` command has room under its size budget.

**Accept** in `tests/tagged_enums.rs` and `tests/generics.rs` on the VM and standalone, with exact spans, completion and formatter cases.

## 10. Fields, rules and visibility

```text
struct Signup {
    email: email
    name: string with { min: 2, max: 50 }
    age: int with { min: 18 }
    password: hidden string with { min: 15 }
}
```

| Field | Other files read | Other files write | In JSON and logs |
| --- | --- | --- | --- |
| `name: string` | yes | yes | yes |
| `token: hidden string` | yes | yes | only if asked |
| `balance: int { private set }` | yes | no, including from input | yes |
| `secret: private string` | no | no | never |

`private hidden` is an error. There is no custom get or set code. `hidden` is built. `private set` and `private` are not.

Built (step 14, part 2, 21 December): `private set` and `private` ([rules](../docs/language.md#private-fields), [security](../docs/security.md#private-fields-are-set-by-their-own-file)). The spelling is a prefix like `hidden` (`balance: private set int`), not the `{ private set }` sketched above, and `private hidden` is `KS_SYNTAX`. Data never sets a private field, in any file; only constructor calls and literals in the declaring file do. The mark is tied to the struct type and `private` values cannot be revealed or serialised from any dynamic path. No opcode, `Val` or image change. Still open: model rows and derived types (steps 19 and 11), a JSON mapping opt-in to drop or default input (step 16), literals inside lists and branches in the declaring file.

Built (step 14, first slice, 21 December): inline rules and every-field reports ([rules](../docs/language.md#field-rules)). `field: T with { .. }` is a hidden refinement `Struct#field` that replaces `T` in the record's rule and at constructor arguments, so images and standalone builds need nothing new. 

**Accept** when input cannot set a `private set` or `private` field, inline rules report every failing field, and derived types and JSON mappings keep the marks. Naming a `private` field elsewhere is an error.

## 11. Variations of a struct

```text
struct PublicUser {
    id from User
    displayName from User.name
    age: int
}
user->toJson(PublicUser, {age: 30})

struct WaitlistSignUp {
    email: email
    struct Api { source: string }
}

struct UsaMember with [Member] { country: "US", zip: Zip }
type AnyMember = UsaMember | GbMember
match m { UsaMember => m.zip  GbMember => m.postcode }
```

`from` derives a field and its rules into a separate struct. A nested variant adds fields and never removes them. Per-country shapes compose a base and are joined by a union, matched by struct type. A literal field is needed only to read a union from data.

**Decided and built (21 December): required fields by case are a `rule match`** ([rules](../docs/language.md#required-fields-by-case)). Lines read as queries over named fields:

```text
rule match (method, country) {
    where method == "card" and country in ["US", "CA"] => [zip]
    where method == "card"                             => []
    where method == "sepa"                             => refuse
    any                                                => [vatNumber]
}
```

| Decision | Detail |
| --- | --- |
| Header `( )`, lists `[ ]` | `( )` names the fields that go in, `[ ]` is a list of values or of required fields |
| `where` joined by `and` only | One line is one case. An `or` is a second line, or `in [..]` |
| `any` is the catch-all, in `match` too | It replaces `_`, also for a skipped payload field. Staged: both work now, `_` goes once the libraries have moved |
| Same errors as `match` | `KS_MATCH` for a forgotten combination, `KS_UNREACHABLE` for a line that never applies |
| Ordinary `match` otherwise unchanged | No guards |
| Rejected | Positional `( )` arms, nested or conditional results, `rule X when Y` |

**Accept** when a changed source rule applies to the derived field, a variant cannot drop a field a union matches by struct and data picks its member by the literal.

Built (step 15 part 1, 21 December): `from` and nested structs ([rules](../docs/language.md#derived-fields-and-nested-structs)). A nested struct is `Outer.Name` composing `Outer`; a derived member resolves in the compiler to the source's type, so there is no opcode, rule field or image change. Decided 21 December: a default is never copied, `Outer.Name` is final, nested structs only add fields (no deeper nesting; own methods only if a real library needs them) and `?` must be written. 

Built (step 15 part 2, first slice, 21 December): literal fields, and three relaxations. A derived field takes an explicit `= value`, checked against the source rule; `?` may differ from the source either way; another file may derive a `private set` field (never `private`), keeping the mark for its own struct. `country: "US"` is a hidden `oneOf` rule of one value that is also the constructor default, so there is no opcode, rule field or image change. Data must hold the literal, which a union read from data needs to pick its member. Closed on the way: a struct in another file could take over a composed private field by declaring it again.

Built (step 15 closed, 22 December): `toJson(Type, extra)` ([rules](../docs/language.md#write-a-value-as-another-struct)) and `Outer.Name` in completion, go-to-definition, references and rename. The view compiles to the target's own checked literal and the built-in `toJson`, so there is no opcode, rule field or image change. Stricter choices, each loosened without breaking code: a same-named field without `from` is not copied, the second argument is a literal, and a list or union is refused.

Decided and built (22 December): unions ([rules](../docs/language.md#unions-of-structs)). `match` names the struct and narrows the same variable; there is no matching by label text. Fields every member shares are readable any time. A union read from data needs one field that is a different literal in every member, checked where it is decoded. The rule reuses existing fields and a mark on the value, so there is no opcode or image change. Open: narrowing with `if`, and unions of models or their IDs.

## 12. JSON in and out

```text
json MemberApi for Member {
    email: "email_address"
    name: "full_name"
}
let m: Member = body->parseJson(MemberApi)
m->toJson(MemberApi)
```

The mapping changes keys only and rules stay on the struct. Unknown keys are dropped by default, with opt-ins to reject them, keep them with `...field` or declare them by composing another struct. A failed request returns 422 listing every problem. Output holds declared fields only, leaves `hidden` out and lets a type's own `toJson()` reshape it. A custom type inside `list<any>` needs `JsonSerialisable`, else the build fails. The chosen spelling puts both options on the mapping:

```text
json MemberApi for Member strict {
    email: "email_address"
}
json OpenApi for Member {
    email: "email_address"
    ...extra
}
```

`strict` rejects unknown keys. `...extra` keeps them in the `map` field `extra`. A mapping has one or neither.

Built (step 16): [key mappings](../docs/language.md#json-mappings), `strict` and `...field`, read and written through `Boundary`, so no opcode or image change. Composing another struct already declares more keys. Not built from this section: a mapped typed body with its automatic 422 (a handler catches `Type` and answers), mapped lists, `JsonSerialisable` for `list<any>` and the tagged enum wire tag.

**Accept** when a mapping round trips, each unknown-key option behaves as named and two bad fields produce two errors in one response.

### Cross-field rules

Built (step 27, 21 December): [rules](../docs/language.md#cross-field-rules). Failures name the rule's `fields` and `describe` lists `crossFieldRules`. Not built: `money`, duration and other native fields, and completion inside a plain rule past its first word. A rule that needs two fields is declared on the struct:

```text
struct Unit {
    health: string
    sitePort: int with { min: 0 }
    rule health == "" or sitePort > 0
}
```

| Decision | Detail |
| --- | --- |
| Expression only | The struct's own fields, literals, comparisons and `and`, `or`, `not`. No function calls, so it stays data, folds and can be read without running code |
| Where it runs | At every check of the struct, after the field rules pass. It joins the same `errors` report and never carries input values |
| Named types first | A format such as a regional postcode needs no new syntax: a library exports a `pattern` type |
| No custom `check:` functions yet | Every refinement would have to call into the VM and `describe` would stop being data only. Revisit if check digits (card, IBAN) become a real need |
| Database questions are `ask` lines | Decided 24 December. A struct check never queries. `ask field free in Model.column` and `ask field exists in Model` run only for a typed handler's body, after that field's own rules pass, under a budget the route names. The unique index still decides on save, and `kscript/orm` reports it on the field |

**Accept** when a failing rule is reported with the field rules on the VM and standalone, a call inside `rule` is rejected at its span and no error carries a value.

## 13. Missing values, errors and placeholders

A missing value must be handled, for example `User->find(id) ?? return "Unknown"`, or by narrowing after `if x == null`. There is no `guard` keyword. A failed `create` or `update` and a database failure raise. Named errors choose the status and can be caught on a function or a type. `_` is only a placeholder: `let _ = 1` is an error and `let [x, _] = extract()` is allowed. Imports may name several items and one `export { a, b }` list may export them (built).

**Accept** when an unchecked nullable use fails checking, `let _ = 1` fails and a raised database error reaches the handler that names it.

## Release checks

For each step add positive and negative fixtures, precise spans, formatter round trips, editor and offline discovery checks, then compare VM and standalone output. Update the owning chapters and run `python3 -B tools/check.py` and the [Rust checks](../docs/status.md). Run affected package tests against the candidate compiler. Verify the previous catalogue during migration, then advance [catalogue.json](../catalogue.json) through the compatibility job with its tag and digest.
