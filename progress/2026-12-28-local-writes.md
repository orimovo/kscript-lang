# A local function that calls itself changes outer `var`s

Parity 01-021. Such a function is a function value made where it is called, which copies what it reads. A new instruction, `Back`, stands before a call by name: the call takes the current values of the `var`s the body assigns and gives them back when it ends, also when it raises. The VM, the built runtime and native output do the same.

Because only a call by name gives anything back, the function is then no value to pass on (`KS_IMMUTABLE`). Two local functions still cannot call each other. One assertion in `tests/language.rs` pinned the old refusal of the write and now pins the refusal to pass it on.

Checks: `cargo test --all-features --test it -- local_writes:: language::a_local`.

Size, Linux x64 musl, local build against main: the production command grows from 3,100,664 to 3,117,688 bytes (+17,024); a built program that only prints grows by 16 bytes, one with a self-calling local function by 48.

After review: a call takes what it is to give back before anything can fail, so a call refused at the recursion limit leaves nothing for the next; and what is written is read from the compiled body, so a `var` of its own with an outer name keeps the function a value.
