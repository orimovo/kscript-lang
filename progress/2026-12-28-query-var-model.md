# A variable keeps the model of its query

A method that returns `Book.Query`, called on its own line on a `var`, left the
variable without its model, so a later `->where` was refused. It keeps it now.
Test: tests/model_filters.rs.
