# A variable holds the rows of one model

A method that returns `Book.Query`, called on its own line on a `var`, left the
variable without its model, so a later `->where` was refused. It keeps it now.

Where the compiler cannot tell which rows a `var` holds, it no longer assumes
the first ones. Tests: tests/model_filters.rs.
