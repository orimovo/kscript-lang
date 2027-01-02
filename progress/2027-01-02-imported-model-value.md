# A model of another file is its value

`database.tables([models.Book])` passed the block's factory and stopped with a
`KS_TYPE` that no `catch` takes. `models.Book` of a library that keeps records is
now the block's value wherever a value goes, also in `let`, as `Book` is in its
own file. An exported component passed by its name still says to call it.

Checked: `tests/model_filters.rs` and the model, block and editor tests.
Not checked: the full run.
