# Types made inside the last declaration of a file

2027-01-01. Gap S-2.

A type written inside a declaration, such as `set<int>` or `email(domains: ["a.com"])`, is a type
of its own that the parser adds to the file after the statement. After an `interface` or `struct`
it was only added when another statement followed. A file that ended with one refused its own
field or method (`KS_TYPE`, unknown or private type), also when it was imported.

`syntax.rs` now adds them after every top statement. Test: `tests/inline_types_at_the_end.rs`.
