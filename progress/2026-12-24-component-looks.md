# One component, a look for each surface

- `look ui => ...` in a `component` draws it for the library imported as `ui`, beside or without `html`. The user chose this form on 2026-12-24.
- A library opts in with `export fn look(value: T): R`. The compiler knows no library by name.
- `Card.ui(state)` is an ordinary checked function. It can also be passed as a value, as can an action (`Card.up`, `cards.Card.up`), which was `KS_FIELD` before.
- Guards (`->can`) and privacy hold through a value: tested from another file.
- The editor resolves, completes and renames in and through looks.
- Review fixes: `[lib.Outer.Token]` no longer gives a constructor that sets a `private set` field. A handler no longer counts the whole look against the function value limit. A member that hides an import, `look Field` and a look in `component card` are errors at their names. The editor reads `clear()` in a look as the component's method.
- Not done here: the `look` export in `kscript/desktop`, and a terminal library.
- Check: `cargo test --locked --all-features --test it component_looks::` and `lsp::`.
