# Steps of your own on a model's rows

Parity row 09-070. `Book.Query` as the type of a parameter or a result is the
model library's `Model`, held to the model `Book`. A function with
`self: Book.Query` is a method of `Book`'s rows, checks its conditions against
`Book`, and the library's verbs follow it. Another model is refused.

`tests/model_filters.rs` covers the chain, a call without the method form and
each refusal. No library changes.
