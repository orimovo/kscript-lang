# Sets from forms and the command line, and sets of structs

A form field and a parameter of `main` can be a `set<T>`, sent or typed as a list is. A set can hold structs made of text, numbers, bools, money, durations, enums, lists and other structs; equal ones are kept once, in the order of their fields taken by name (parity 03-074).

Checks: `cargo test --all-features --test it -- set_values::`.
Gaps: a struct with a `hidden` field, a function, a `map` field or a date field is refused as an item.
