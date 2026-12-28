# Forget a kept result

Row 10-010 works. `forget(rates)` drops what the add-ons of `rates` keep in
this process, and `forget(rates, "EUR")` one result. Other processes keep theirs.
Test: tests/add_on_slots.rs.

A slot now begins with the digest of its function, which is how it is found.
Size here: a `--native` build of a small program that calls `forget` is 424
bytes larger than without the call.
