# A variable holds the rows of one model

A method that returns `Book.Query`, called on its own line on a `var`, left the
variable without its model, so a later `->where` was refused. It keeps it now.

A `var` now holds the rows of one model, or of none. It keeps the model when it
is given the same one, also by `=`, and has none after it is given anything
else. A function value or a local function takes no model from a `var`; use a
`let` there. Tests: tests/model_filters.rs.
