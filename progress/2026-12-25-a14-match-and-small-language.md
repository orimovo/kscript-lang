# Match arms, callbacks without a result and ten small rows

Unreleased. Parser and lexer changed, so it needs an independent reader of `src/syntax.rs`. `src/compiler/written.rs` (which SQL is written in the program) now reads blocks in arms.

| Row | Now |
| --- | --- |
| 01-006 | Arms take `1, 2`, `3..7`, `7..=10`, blocks, `echo`, `return`, `break`, `continue`, `x += 1` |
| 01-022 | `fn(x) { echo x }`, `fn(x) => echo x` and a local `fn` with no result give `null` |
| 01-026 | A `self:` function is a method in its own file, after type methods, imports and built-ins |
| 01-035 | `x?->upper()` |
| 01-064 | `Size.values` |
| 17-006 | `==` between types that are never equal is `KS_TYPE` |
| 17-012 | A longer fence holds a shorter one |
| 17-013 | A byte order mark is skipped |
| 17-014 | `and`, `or`, `not`, `for` name enum members |
| 17-015 | 4096 enum members. The limits are named |

| ⚠️ Behaviour change | Before |
| --- | --- |
| `1 == "a"` does not compile, unless both sides are optional | It was `false` |
| Ranges or values of arms that overlap do not compile | A range arm never matched a number |
| `1..5 =>` as an arm matches numbers | It never matched |
| No enum member is called `values` | It was a name like another |
| Completion after `Size.` also offers `values` | Members only |

Not done: a local function still cannot call itself (01-021).

| Check | Command |
| --- | --- |
| Related tests | `cargo test --test it -- language:: match_ rule_match tagged_enums struct_unions methods:: script_text open_functions safe_arrow enum_values own_methods formatter function_types nullability named_imports contracts:: interpolation written_sql typed_errors add_ons completion lsp:: block_editor` |
| Full suite and libraries | On the pull request |
