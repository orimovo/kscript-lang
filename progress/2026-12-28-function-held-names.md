# A function holds only the variables that it names

Any function value kept every `var` that held the rows of a model from being
given other rows, also one it did not read. Now only those that its body names
are kept so. Test: tests/model_filters.rs.
