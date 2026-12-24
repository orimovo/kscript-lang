# `row ?? {}` compiles again

- Since literals take defaults (#318), `let book: Book = found.row ?? {}` was `KS_FIELD` at build time. In 0.16.0 it compiled, and was refused only when the row was missing. The language guide and `kscript/orm` use this line.
- An empty literal in a fallback, a ternary, a `match`, a list or before `catch` is again checked when it is reached. It still takes the defaults when every required field has one, and `let book: Book = {}` is still refused at build time.
- Found by the storage test of kscript-libraries, which no check in this repository runs.
- Regression: `cargo test --locked --features host --test it literal_defaults::an_empty_fallback`. It runs each place in the VM and as a built program.
