# Sets from forms and the command line, and sets of structs

A form field and a parameter of `main` can be a `set<T>`, sent or typed as a list is. A set can hold structs made of text, numbers, bools, money, durations, enums, lists and other structs; equal ones are kept once, in the order of their fields taken by name (parity 03-074).

Checks: `cargo test --all-features --test it -- set_values::`.
Gaps: a struct with a `hidden` field, a function, a `map` field or a date field is refused as an item.

Size of the three rows together (02-087, 02-095, 03-074), Linux x64 musl, local build against main: the production command grows from 3,079,992 to 3,099,096 bytes (+19,104); a built program that reads an int type and a set from its words grows from 807,064 to 809,800 bytes (+2,736).

After review: the deadline now stops the sorting of a set, a type made on a hidden type lists no values in `describe`, and a `hidden set<T>` parameter of `main` takes its words.
The set is sorted by a merge sort that stops when the deadline or the end of the request comes, and the one shared sort of the program no longer panics when the answers it is given change.
