# A type's own method wins over a built-in, also where no type is written

Bug, also in 0.16.0 and 0.17.0: a method of a struct from another file or a package, with the name of a built-in such as `get`, was never called. `value->get("k")` ran the built-in map `get` with no diagnostic. Found in `2026-12-25-a11-storage-calls.md`.

## ⚠️ Behaviour changes, for the change list

- A type's own method now wins over the built-in of the same name on a value of no written type. Code that expects the built-in's result type can get `KS_TYPE`, which names the method that ran and the type it gives.
- A call on a value written as a type whose file is not imported now runs the type's method, when this file could import it. It was `KS_METHOD`.
- Such a call stops with `KS_UNTYPED_CALL` where the method needs a right.
- Such calls nested deep in each other's arguments stop the build with `KS_LIMIT`: past eight where one type has the method, four where three do.

## Rule

| Case | Now |
| --- | --- |
| Written type, imported here | Own method, over a built-in and over an imported function of the same name |
| No written type, or a type that this file does not import | The struct's method, when this file could write the type, else the built-in |
| The method needs a right and this file could write the type | `KS_UNTYPED_CALL`: give the variable its type |
| A package and a type of the application | Built-in, as before |
| `->type()` and `any->toJson()` | Unchanged: built-in |

An argument that calls something takes no type from the picked method's parameter. The call marks its own checks where it emits them, so nothing reads the argument's instructions.

Each branch compiles its arguments again, so picks among arguments multiply. One call is compiled at most 256 times; past that the build stops. With that bound the worst case found takes 0.12 s to check (release build, macOS), and no library, README example or site file on `main` makes any pick. Compiling each argument once is a later change.

A pick never uses a right, so holding a value gives a caller nothing. `check` warns with `KS_BUILT_IN_NAME` at a method that needs a right and has the name of a built-in of a map. A struct value carries its type when some call picks by it, in a field that fits in the value's existing padding. Rules are in [language.md](../docs/language.md#a-types-own-method-wins).

Check: `cargo test --locked --features host --test it -- method_wins:: pick_rights::`. The names come from `kscript describe`, so a new built-in is covered without a change.
