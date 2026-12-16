# Language contradictions

Places where the language disagreed with itself or with its documentation. Every row was reproduced with the CLI on 16 December 2026 (macOS arm64). The maintainer accepted the first-listed proposal of every row, including the ⚠️ behaviour changes. The tables below keep the original evidence, which shows the behaviour **before** the fix. The owning chapters describe the current rules.

- **Evidence** shows `input` → result. A code such as `KS_SYNTAX` is the diagnostic returned.
- ⚠️ marks a fix that changes the behaviour of programs that ran before.

## Resolution

Regressions live in [language](../tests/language.rs) and [methods](../tests/methods.rs) unless noted. Rules live in the [language chapter](language.md) and [native types](native-types.md).

| Rows | Status | Still open |
| --- | --- | --- |
| 1, 3–21, 23, 25, 26, 28–33 | ✅ Fixed as proposed. Row 7: a stored `length` key never hides a map's size | — |
| 2 | ⚠️ Partial. A `fn` value or declared name works as a callback, as `let g = double` and when called | Storing a function in a list or map, returning it, `var` and passing it to a user function still report `KS_CALL`. This needs a runtime function value |
| 22, 27 | ✅ Fixed. `kscript check` reports `KS_CATCH` and `KS_NAMING` warnings and a lowercase type name is an error. Enum members in capitals, such as `GET`, keep their protocol spelling. `kscript/lsp` 0.3.0 shows the warnings | — |
| 24 | ✅ Every fatal code is listed in the [fatal failures table](language.md#fatal-failures) | Whether arithmetic and index faults become catchable types |

## Documented but not implemented

| # | Contradiction | Evidence | Proposed fix |
| --- | --- | --- | --- |
| 1 | The [selection pipeline](language.md#keep-the-distinction-between-data-and-operations) is the chapter's main example. Lists have no `filter`, `map` or `sortBy`, and shorthand callbacks do not parse | `users->filter(.active)` → `KS_SYNTAX` | Label the example as planned now. Then add the three methods with function arguments before the `.active` shorthand |
| 2 | A function is a value only in `let f = fn(x) => …`. It cannot be an argument, and a declared function cannot be stored | `xs->map(fn(x) => x * 2)` → `KS_SYNTAX`. `let g = double` → `KS_NAME` | Accept `fn` expressions and declared function names wherever an expression is allowed |
| 3 | [Native types](native-types.md) lists `decimal`, `date`, `datetime`, `url`, `password`, `regex` and `color`. None exists. A signature example in the language chapter uses `datetime` | `let d: date = "2026-01-01"` → `KS_TYPE` | Move unimplemented names to a planned table. Keep examples to types that `kscript describe` reports |

## Values and operators

| # | Contradiction | Evidence | Proposed fix |
| --- | --- | --- | --- |
| 4 | Numbers compare by value alone but not inside a list or map | `1 == 1.0` → `true`. `[1] == [1.0]` → `false`. `[1, 2]->contains(1.0)` → `true` | ⚠️ Use the scalar comparison for elements, so equality agrees with `contains` |
| 5 | A float prints like an integer, so the printed value hides its type | `6 / 2` prints `3` with type `float`. `7.5->floor()->type()` → `float`. `"3"->toNumber()->type()` → `int` but `"3.0"` → `float` | ⚠️ Print a float with a decimal point (`3.0`). Return `int` from `floor`, `ceil` and `round` |
| 6 | Money does not round-trip. The printed form is not valid source, and a documentation comment uses a third form | `echo GBP19.99` prints `GBP 19.99`. `echo GBP 19.99` → `KS_SYNTAX`. Docs comment `// GBP59.97` | ⚠️ Print the literal form `GBP19.99`. Otherwise correct the comment and state that output is display-only |
| 7 | Three spellings for size, and maps lack one of them. This also breaks "a dot reads a property, an arrow calls a method" | `[1, 2].length`, `->length()` and `->count()` all give `2`. `{a: 1}->length()` → `KS_METHOD` | Keep `.length` as the property. Remove `->length()`. Keep `->count()` only if it gains a predicate |
| 8 | Membership has four spellings whose meaning depends on the receiver | `{a: 1}->has("a")` and `->contains("a")` both `true`. `cidr->contains(ip)` is membership, but `contains` on other native types is a text search. `ip->in(cidr)` and `ip in cidr` also exist | Use `in` and `contains` for membership, `has` for map keys only, and rename the text search on native types to `includes` |
| 9 | Each logical operator has two spellings | `true and false`, `true && false`, `not true`, `!true`, `true or false`, `true \|\| false` all run | Keep the words, which match flags such as `not last`. Have `kscript fmt` rewrite the symbols, then reject them |
| 10 | `match` and `? :` are expressions. `if` is not | `let x = if true { 1 } else { 2 }` → `KS_SYNTAX`. `let x = true ? 1 : 2` → `1` | Accept `if … else` as an expression. Keep the ternary for one-line cases |
| 11 | `+` converts a number to text, yet equality and the other operators never convert | `"a" + 1` → `a1`. `"1" == 1` → `false`. `[1] + [2]` and `"ab" * 2` → `KS_OPERATOR` | ⚠️ Reject `string + number` and point to interpolation. Otherwise document `+` as the single converting operator |
| 12 | Declared types convert text unevenly | `let d: duration = 5` → `5s`, but `5m + 1` → `KS_OPERATOR`. `let m: money = "GBP1.50"` works. `let x: int = "5"` → `KS_TYPE`. `let h: handle = "joan"` → `KS_HANDLE` | ⚠️ Require a unit for durations. State one rule: text converts only to types whose literal form is text |
| 13 | `%` truncates towards zero. `divFloor` exists with no matching remainder | `-7 % 3` → `-1` | Add `modFloor` and document that `%` pairs with truncating division |
| 14 | `semver->bump` takes a string where the call grammar uses contextual enum words, and a wrong word fails only at run time | `v->bump("minor")` → `1.3.0`. `v->bump(minor)` → `KS_NAME`. `v->bump("wibble")` → `KS_ARGUMENT` at run time | Declare `bump(part: major \| minor \| patch)` so the word is checked at compile time |
| 15 | A literal money list has no `total`, but the same list with a declared type does | `[GBP1, GBP2]->total()` → `KS_METHOD`. `let xs: money[] = …; xs->total()` → `GBP 3.00`. `->sum()` works on both | Infer `money[]` for a list literal of money, or drop `total` in favour of `sum` |

## Access, strings and iteration

| # | Contradiction | Evidence | Proposed fix |
| --- | --- | --- | --- |
| 16 | A missing map key has three outcomes | `m.b` → `KS_FIELD`. `m["b"]` → `KS_INDEX`. `m->get("b")` → `null` | Use one code, `KS_KEY`, for both failing forms. Keep `get` as the tolerant read |
| 17 | A negative position is an error in one place and silently empty in another | `[1, 2][-1]` → `KS_INDEX`. `[1, 2]->take(-1)` → `[]` | ⚠️ Return `KS_ARGUMENT` from `take`, `skip` and `repeat` for a negative count |
| 18 | A double-quoted string cannot contain a literal `{` by escaping | `"a \{ b"` → `KS_SYNTAX` invalid escape. `"a {{ b"` → `KS_SYNTAX` unterminated string. Workarounds: `"a {'{'} b"` or single quotes | Add the `\{` escape. Report "Unclosed interpolation" for the second case |
| 19 | Escapes are the JSON set only, without saying so | `"é"` → `é`. `"\x41"` and `"\u{e9}"` → `KS_SYNTAX` | Document the set, or add `\u{…}` |
| 20 | `in` tests membership on strings, maps and lists. `for … in` iterates lists only. The chapter says map "iteration follows sorted key order" | `for c in "ab"` → `KS_TYPE` "Value does not satisfy the declared type". `for k in {a: 1}` → `KS_TYPE`. `for k, v in {a: 1}` → `KS_SYNTAX` | Iterate map keys in sorted order and string characters. Add `for k, v in map` |
| 21 | A reversed range counts down without being asked | `for i in 3..0` prints `3 2 1` | ⚠️ Make a reversed range empty and add an explicit `by -1`, or document the direction rule next to ranges |

## Errors and handlers

| # | Contradiction | Evidence | Proposed fix |
| --- | --- | --- | --- |
| 22 | In `catch`, a lowercase word binds every error and a capitalised word filters by type. The rule is not written down, and `throw` requires the capital | `catch custom { }` catches `Custom`. `catch Other { }` lets it through. `throw custom "x"` → `KS_SYNTAX` | Document the rule. Report a diagnostic when a lowercase catch name matches a thrown type apart from case |
| 23 | `catch => 1` is a fallback value after an expression, and discards its value as a function-level handler on the next line | `echo risky() catch => 1` → `1`. `fn f() => risky()` then `catch => 1` on the next line → `f()` is `null` | ⚠️ Return the handler's expression from the function, matching "with `=>`, a function returns its expression" |
| 24 | The chapter says only host permission failures, limits and assertions are fatal. Arithmetic and access faults are fatal too, while a failed conversion is not | `echo (1 / 0) catch => 5` → `KS_DIV_ZERO`. Same for `KS_INDEX` and `KS_OVERFLOW`. `echo "x"->toInt() catch => 5` → `5` | List every fatal code in the chapter now. Then decide whether arithmetic and index faults become catchable types |
| 25 | Several different mistakes share one unhelpful message | `match x { 1 => "a" }` without `_` → "Expected a name". `if 1 => …` → "Value does not satisfy the declared type" | Add "Add a `_` arm" and "Expected bool, got int" |

## Names and declarations

| # | Contradiction | Evidence | Proposed fix |
| --- | --- | --- | --- |
| 26 | The chapter keeps `=>` on the header line. Loops and route blocks enforce it and functions do not | `while n < 1` then `=> n += 1` → `KS_SYNTAX` "Expected => on the same line". `fn f(x: int): int` then `=> x` → runs | ⚠️ Reject the split form for `fn`. `kscript fmt` can join the lines |
| 27 | The [naming rule](language.md#naming-and-bindings) is not enforced, except for block hook names. Row 22 depends on type names being capitalised | `let first_name = 1`, `fn f_snake()`, `type user { … }` and `enum Colour { Red }` are all accepted | Warn in `kscript check`, exempting external spellings. ⚠️ Make a lowercase type name an error, since `catch` relies on it |
| 28 | A declared `fn` and a `fn` value follow different rules | Declared: parameter types required, cannot read a top-level `let` or `const` (`KS_NAME`), only an `export const`. Value: `let f = fn(x) => x + top` runs untyped and captures `top`. A nested `fn` declaration → `KS_SYNTAX` "Only allowed at top level" | Let a declared function read top-level `const`. Allow nested declarations as sugar for a `fn` value |
| 29 | `text` and `number` are accepted as type names but `kscript describe` does not list them | `let x: text = "a"` and `let y: number = 1` run. `y->type()` → `float` | Remove both aliases, or list them with their target types |
| 30 | A word of three capitals followed by a digit is always read as money, so such names cannot be bound | `let MAX1 = 5` → `KS_DUPLICATE` "Reserved for a money literal" (**changed in this branch**: before, the declaration was accepted and every later use failed as a bad literal) | Lex money only for known currency codes, which frees `MAX1`, `UTF8` and `ISO8601`. Until then also reject the two forms that still slip through: `import … as USD5` and `enum SHA1 { a }` are accepted, then `USD5.x` → `KS_CALL` and `SHA1.a` → `KS_CURRENCY` |
| 31 | `catch` and `finally` start a clause but are also valid binding names, so a bare `return` cannot be followed by a handler on the same line | `let catch = 1; echo catch` → `1`. `try => return catch => echo 1` → `KS_SYNTAX` | ⚠️ Reserve both words |

## Undocumented limits

| # | Limit | Evidence | Proposed fix |
| --- | --- | --- | --- |
| 32 | An `else if` chain nests one level per branch | 46 branches run. 47 → `KS_SYNTAX` "Nesting limit exceeded" | Parse the chain as a flat list, and compile it without recursion. Until then, document the limit and suggest `match` |
| 33 | The 4,096 locals budget counts every declaration in a function or script, not the live ones | 4,096 single-use `let` in separate blocks run. 4,097 → `KS_LIMIT` | Document it as a per-body declaration limit, or count the peak of live slots |
