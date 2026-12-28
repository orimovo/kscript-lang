# A local function that calls itself

A local `fn` may call itself (parity 01-021). Such a function is made into a function value where it is called, instead of being expanded there, and holds itself under its own name. The VM did not change.

Checks: `cargo test --test it local_function`.
Gaps: it cannot change an outer `var`, and two local functions cannot call each other.

Size, Linux x64: the production command grows from 3,087,096 to 3,090,448 bytes (+3,352).
