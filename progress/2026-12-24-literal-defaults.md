# Literals take defaults

- `let card: Card = {title: "a"}` now works when every other field has a default. Before, it was `KS_FIELD`.
- It holds wherever a literal meets its type: bindings, arguments, results, nested fields, lists, `?:`, `match`, `??`, unions, and `cards->push({title: "a"})` on its own line.
- Components gain most. They have no constructor, so their defaults did nothing.
- ⚠️ An optional field with a default (`tag?: string = "new"`) now gets it in a literal. It was absent before.
- ⚠️ A literal for a union is now checked as the struct its label names, so a misspelt field there is `KS_FIELD`.
- Not filled: parsed data, bound maps, `merge`, the result of an `action`, and another file's `private` fields.
- ⚠️ `cards->push({title: "a", nope: 1})` on its own line is now `KS_FIELD`. The unknown key was dropped before.
- Check: `cargo test --locked --test it literal_defaults::`.

## Independent review

Each was reproduced with a program, on the VM and in a standalone build, before it was fixed.

| Found | Now |
| --- | --- |
| A literal before `catch` was not filled, so `{x: 1} catch => {x: 9}` silently gave the handler's value | Both sides are checked at compile time and filled |
| A local function compiled for one typed call left its defaults in the literal of the next, untyped call | Each call starts without the types of the others |
| A function with the name of a struct with `requires` gave its parameter defaults to literals, and to structs composing it | Only a constructor the compiler made gives defaults |
| A map the compiler makes for a library's `FieldType` took defaults for keys it had left out on purpose | Only literals in the source are filled |
| A struct literal inside an action's result passed `check` and failed when it ran | It is filled. The result itself is not |
| A private default under a `hidden` or `private` field passed `check` and failed when it ran | `KS_FIELD` at compile time, as in a list |
| A component or model did not take the defaults of a struct in its `with [...]` | It does, from the struct's own file. Two unrelated structs with the field give none |
| A union label held in a constant picked no struct | It picks one |
| Each literal scanned every statement of the module that declares its type | It asks the constructor. 8,000 short literals in 8,000 functions: 2.06 s before, 0.66 s now (debug build) |

Not used: the defaults of a struct with `requires`. It has no constructor and is only a part of others. Its literal must write each field, as before.
