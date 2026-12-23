# A method on its own line updates its `var`

| Change | Detail |
|---|---|
| ⚠️ Bare `x->verb(..)` | Stores the result when it has the receiver's type: built-in, own and library methods. It did nothing before |
| ⚠️ Nowhere to store | A `let`, parameter, temporary, untyped value, `match` arm or list of other items is a build error (`KS_IMMUTABLE`, `KS_UNUSED_RESULT`) |
| ⚠️ Plain functions | A bare call that gives back its first argument's type is `KS_UNUSED_RESULT`. `let _ = check(x)` keeps a call made for its failures |
| ⚠️ `pop` | Gives the last item and shortens its `var`. It gave the shortened list. An empty list is `KS_INDEX` |
| Errors | `KS_METHOD` and `KS_CALL` name what is missing and suggest the real name (`method`, `function`, `suggestion`, `fix`). `KS_METHOD` now points at the name |
| ⚠️ `split` | Returns `list<string>`, and an item of a `list<string>` is a `string`, so more mistakes fail the check |
| Editor | An update counts as a write, so `var` to `let` is not offered. Quick fixes apply the suggestions |

[Rules](../docs/language.md#methods-on-their-own-line). Check: `cargo test --locked --all-features --test bare_updates --test index_assignment --test methods --test lsp`.

Needs kscript-libraries with the results of `pop` and validators in use: graph, latex, routes, style, migration, caddy, kubernetes and nginx fail to compile in `catalog/371.1`, and so do the tests of cache, html and latex. `catalog/438.1` has the fixes.

A result that may hold the changed value under another type (a refinement, a record with the same fields and types, a plain `map` from a record's method, text as `email` or the reverse, a composed type, a contract, a union, `T?`, `any`) is refused too. An independent review found that gap and an exponential compile of nested keys. Both have regressions.

⚠️ A contract method with no result type is met only by a method that returns no value (`KS_CONTRACT`). A bare call through the contract would drop that value. `=> put(n)` counts as no value when `put` is a function of the same module that returns none.

Gaps: a bare call of your own method on `rows[0]` is refused rather than stored. A function value such as `fn() => xs->push(1)` returns the new list and changes nothing. A plain function whose result is `any`, may be null or is not declared, or one held in an untyped map, is not checked. A missing method on an untyped value is named when run, without a suggestion.
