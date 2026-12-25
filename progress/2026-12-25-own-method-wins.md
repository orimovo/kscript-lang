# A type's own method wins over a built-in, also where no type is written

Bug, also in 0.16.0 and 0.17.0: a method of a struct from another file or a package, with the name of a built-in such as `get`, was never called. `value->get("k")` ran the built-in map `get` with no diagnostic. Found in `2026-12-25-a11-storage-calls.md`.

| Case | Now |
| --- | --- |
| Written type | Own method, over a built-in and over an imported function of the same name |
| Item of a written `list` or union | Own method |
| Written type from a file that is not imported | `KS_METHOD`, not the built-in |
| No written type | Picked when it runs: the struct's method, else the built-in |
| Struct that is not exported, called from another file | `KS_PRIVATE` when it runs |
| `any->toJson()` | Unchanged: built-in |
| Bare call, such as `kept->remove('name')` | Calls the own method, as in one file |

A struct value now carries its type when some call picks by it, in a field that fits in the value's existing padding. Rules are in [language.md](../docs/language.md#a-types-own-method-wins).

| Limit | Detail |
| --- | --- |
| Access | A method that a call may pick counts as called: its package needs the access it uses |
| Cost | Only calls with no written type, on a name that some struct declares |

Check: `cargo test --locked --all-features --test it -- own_methods:: records:: bare_updates::`. The names come from `kscript describe`, so a new built-in is covered without a change.
