# Language and calls

[Plan](../README.md) · [Native types](native-types.md)

## Working helper examples

The [helper script](../examples/helpers.kscript) uses text splitting, immutable updates and list chunks. Run `kscript examples/helpers.kscript`. The [tests](../tests/methods.rs) cover bounds, conversions, missing keys and completion for overloaded calls. A `money[]` value also supports `->total()`. An empty typed list returns null. Use `kscript describe` for the current receiver, name, positional argument count and return type.

Use `text->utf8Bytes()` for an `int[]` of UTF-8 bytes. The 10,000-item limit counts bytes here, so `'é'->utf8Bytes()` uses two items. Decode with `bytes->utf8Text()`. It returns null for non-integers, values outside 0 through 255 or malformed UTF-8. Empty input round-trips and embedded zero bytes are preserved.

Use `n->divFloor(divisor)` for exact integer division rounded towards negative infinity. For example, `(-7)->divFloor(3)` returns −3. Zero and signed overflow produce `KS_DIV_ZERO` and `KS_OVERFLOW` respectively.

Use `value->containsOnly(allowed)` to check that every Unicode scalar in a string belongs to a set of allowed characters. It is case sensitive. Empty text passes, so a required digit sequence needs `value != "" and value->containsOnly("0123456789")`.

Port named helper flags explicitly. For example `'archive.tar.gz'->before('.', last)` becomes `'archive.tar.gz'->before('.', true)`. Function choice groups and named arguments still use the normal binder. Method callbacks, variadic push beyond two arguments and general named method flags remain open. Text offsets here count Unicode scalar values. Case-insensitive searches use ASCII folding. Map keys are strings and iteration follows sorted key order.

## Keep the distinction between data and operations

```kscript
let domain = user.email.domain
let names = users
    ->filter(.active)
    ->sortBy(.createdAt, descending)
    ->map(.name)
```

A dot reads a property. An arrow calls a method. Retain shorthand callbacks such as `.active` and `->trim()`. The punctuation communicates intent and carries no performance target.

## Naming and bindings

| Existing idiom | Proposed spelling |
| --- | --- |
| `$user.first_name` | `user.firstName` |
| `@get_user($id)` | `getUser(id)` |
| `$value->to_string()` | `value->toString()` |
| `file_path`, `one_of` | `filePath`, `oneOf` for the type refinement rule |
| `@Joan` as a handle | `@Joan` |

Use lower camelCase for bindings, constants, labels, enum values, methods and functions. Use PascalCase for declared types, enums and components. Preserve external spellings for JSON, environment keys, database columns and public protocols. Keep `.kscript` readable. Evaluate `.ks` as an additional extension after checking editor and OS conflicts.

Propose `let` for immutable bindings, `var` for reassignment and `const` for compile-time values. Decide collection mutation separately. Infer static types where possible, require explicit nullable `T?`, narrow after checks and support `?.` and `??`. Distinguish nullable values from omitted arguments.

## Calls are a language feature

Preserve the [existing binder semantics](https://github.com/orimovo/kscript/blob/master/docs/language.md) for user functions, built-ins, extensions and components. Example signature sketches omit bodies.

```kscript
fn copy(to: filePath, recursive?: bool, overwrite: bool = false)
fn updateUser(add|remove: User)
fn findUser(id: int | email: email | username: handle)
fn schedule(task: Task, (at: datetime | after: duration)?)
fn send(to: email, (text: string | template: Template), now|later?: bool)
```

| Form | Rule |
| --- | --- |
| `to: filePath` | Required parameter. Support positional arguments before named arguments where the signature permits. |
| `recursive?: bool` | Optional flag. Omission is distinct from an explicit false unless a default applies. |
| `overwrite: bool = false` | Apply the default only when omitted. |
| `add\|remove: User` | Exactly one named choice of the same type. |
| `id: int \| email: email` | Exactly one named choice with different types. Parenthesise alongside other parameters. |
| `at\|after?: date` or `(at: datetime \| after: duration)?` | Zero or one named choice. |
| `id: int\|uuid` | One parameter accepting a union of value types. |

A group has no per-member defaults. Preserve the current rule that null or false counts as absent **within a group** and missing members are null in the body. Check dynamic cardinality at runtime. A native type's `oneOf` restricts values and is separate from these parameter groups.

```kscript
folder->copy(to: "/dir", recursive)
folder->copy(to: destination, not recursive, overwrite)
folder->copy(to: destination, recursive: config.recursive)
findUser(username: @Kyle)
schedule(task)
schedule(task, after: 30m)
```

The desired shorthand `folder->copy(to: /dir, recursive)` needs a grammar test against division, regex literals, spaces and Windows paths. Keep quoted paths portable. Today's file API includes `->copy_to(path)`. The folder example proposes a new API, beyond a case rename.

**Boolean flags and local variables.** If an in-scope variable has the same name as the boolean parameter at its positional slot, the call reads the variable. For example, `authorize(permitted)` passes false when the local value is false. After a named argument, in a choice group or at a different position, spell out a colliding name as `recursive: recursive` or `recursive: true`. Ambiguous shorthand produces `KS_ARGUMENT`. Unshadowed flags retain their usual shorthand.

### Acceptance examples

- Reject `findUser()`, two choices, positional group members, duplicate labels, unknown flags and incompatible values. Highlight the offending token and offer remaining valid choices.
- Accept omitted optional groups, explicit false and dynamic flags. Test missing, null and false independently.
- After `schedule(task, at: when, ▏)`, hide both alternatives. Test caret positions before and after commas, replacement spans, inserted text, hover, signature help and no suggestions inside comments or strings.

## Other proposals to prototype

Use records or structs with methods and composition. Resolve compatibility with existing `type`, joined types, factories and `extend` before introducing `struct` or `impl`. Prototype typed failures with `T!`, propagation and `catch`. Reserve `??` for absence so failures cannot disappear into a default. Test cleanup on error, return and cancellation. Keep dynamic input possible with explicit checks at typed boundaries.

## Typed blocks from libraries

A direct import can expose a block by exporting an ordinary function named `block`. For example, save this file as `badge.kscript`.

```kscript
export interface Badge { title: string, visible: bool }

export fn block(title: string, visible: bool = true): Badge {
    return {title: title, visible: visible}
}
```

Save this caller beside it as `main.kscript` and run `kscript main.kscript`. It prints `Ready`.

```kscript
import "./badge.kscript" as tag

let badge = tag {
    title: "Ready",
    visible: true
}
if badge.visible { echo badge.title }
assert(badge == tag.block(title: "Ready"))
```

The parser translates `tag { title: "Ready" }` to `tag.block(title: "Ready")`. The alias determines which direct import supplies the function. Renaming the alias changes the spelling of the block. The same rule lets [the providers library](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-providers) offer `environment { name: "stage", kind: "site", port: 9090 }` when imported as `environment`. Both `environment` and `block` remain ordinary identifiers.

- Put the opening brace on the same line as the alias. Supply at least one `label: expression` field. Separate fields with commas. A trailing comma is allowed. Use explicit values for flags, including `visible: false`.
- The first field distinguishes a call from a statement body. `if ready {}`, `while ready {}` and `for item in items {}` keep their meaning. For a function requiring no arguments, use `tag.block()`.
- Fields evaluate once in source order. The [ordinary call rules](#calls-are-a-language-feature) check names, types, defaults and alternatives. A field can take a nested block or a typed interface. Checking or formatting the caller never runs the library. Locks, visibility and host grants apply exactly as for the qualified call.
- Older compilers reject this brace syntax. For an existing export, keep the explicit call or replace its named argument list with the block. Existing calls continue to work.

The [block tests](../tests/typed_blocks.rs) cover both execution paths, invalid fields, editor suggestions and denied host access.

### Blocks with children

A library can export an interface and a `block` function returning it. The arguments in parentheses initialise the block. Each child must be an exported function from that library whose first required parameter is `self` of the same interface type and whose result is also that type. The compiler supplies `self` and checks the remaining arguments as ordinary calls. The words `routes`, `environment` and `get` have no special meaning outside their imports.

For example, after adding `kscript/providers`, use this setup in a development script. Each call receives the preceding result. The block returns the final setup.

```kscript
import "kscript/providers" as environment

let site = environment(name: "staging", kind: environment.Process.site) {
    run(entry: "web.kscript", port: 8081)
    check(path: "/up", every: 60)
}
assert(site.port == 8081 and site.health.every == 60)
```

For a selection block such as [routes](packages.md#text-routes), the library also exports three functions. Given a state type `S`, a handler value type `V` and a result type `R`, their signatures are `matches(self: S): bool`, `handle(self: S, value: V): R` and `finish(self: S): R`. These hook names and `block` are reserved for the protocol within this scope.

The compiler calls each child in order and tests its returned state with `matches`. On the first match it executes that handler body and passes its return value to `handle`. A handler's `return` leaves only that handler. Later children and their arguments are skipped. If no child matches, `finish` receives the last state. Handlers can use enclosing locals. The compiler emits direct calls and branches for both backends. See [the scoped call tests](../tests/typed_blocks.rs).

## Package-defined docblocks

A direct import alias selects the handler for a matching fence. Here the ordinary library export `export fn docblock(source: string): int => source.length` receives the raw body.

````kscript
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
    if request.method == http.Method.GET { return http.ok }
    return http.methodNotAllowed
}
```

In the compiler preview, `export const badRequest: StatusCode = 400` exposes `http.badRequest` as a value. A declaration can use a boolean, integer (including a negative integer), floating point or string literal, or a visible enum member. An explicit type can refine the underlying value. Native constants such as `export const queue: slug = "reading-plan"` are checked even when unused. The same typed value is available to field access and default arguments. Calls, interpolation, containers and module initializers are rejected. The compiler checks the declaration even if unused and inlines referenced values. A local `const` retains its ordinary scope and expression rules. A function can see module declarations such as `export const`. It cannot capture a binding from the top-level script body.

A declared field must be present even when its value may be null. Extra fields are preserved. Known literals are checked at compile time. Dynamic maps are checked at typed boundaries on the VM and in standalone applications. Nested checks stop at depth 48. User-defined types can be nullable. Arrays and unions of user-defined types remain unsupported.

An exported function can declare a required first parameter such as `self: Setup` for arrow calls. A named receiver matches its defining declaration across aliases. A different package declaring its own `Setup` does not receive those methods. Built-in method conflicts still need an explicit qualified function call. Project completion follows the same visibility and graph lock rules. The [contract tests](../tests/contracts.rs) and [method tests](../tests/extensions.rs) exercise both backends.
