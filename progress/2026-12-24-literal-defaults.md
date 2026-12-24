# Literals take defaults

- `let card: Card = {title: "a"}` now works when every other field has a default. Before, it was `KS_FIELD`.
- It holds wherever a literal meets its type: bindings, arguments, results, nested fields, lists, `?:`, `match`, `??`, unions, and `cards->push({title: "a"})` on its own line.
- Components gain most. They have no constructor, so their defaults did nothing.
- ⚠️ An optional field with a default (`tag?: string = "new"`) now gets it in a literal. It was absent before.
- ⚠️ A literal for a union is now checked as the struct its label names, so a misspelt field there is `KS_FIELD`.
- Not filled: parsed data, bound maps, `merge`, the result of an `action`, and another file's `private` fields.
- Check: `cargo test --locked --test it literal_defaults::`.
