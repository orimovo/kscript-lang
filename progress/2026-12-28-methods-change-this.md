# A method may change `this` (parity 17-003)

28 December, branch `feat/fence-types`
([language](../docs/language.md#a-method-that-changes-this)).

## Verified

- `tests/takes_this.rs`: VM, built program and native build give the same output; a
  `throw` leaves the `var`; eight other ways of calling are refused; a value of no
  written type stops with `KS_UNTYPED_CALL`; composed, generic and imported types.
- Size: see [performance](../docs/performance.md). A built program does not change.

## Gaps

- The `var` still holds the value while the method runs, so a method that grows a
  list copies it once for each call. `xs->push(x)` on a `var` does not.
- A field of `this` is not patched in place, as for any `var` of a struct.
- A receiver is read before the arguments run: an argument that changes the same
  `var` is overwritten.

## Seen on main, not touched

With a local `cargo test --all-features`, `block_editor::scoped_navigation_resolves_only_eligible_exports`
and `debug::protocol::a_function_that_only_reads_is_called_while_paused` fail on
`origin/main` too.
