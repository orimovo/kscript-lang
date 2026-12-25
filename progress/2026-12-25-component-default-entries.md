# A live component's default with a map or record crashed the program

| | |
| --- | --- |
| Seen | `settings: map = {sort: "name"}` in a live component: `kscript check` passed, `kscript run` and a test ended with a stack overflow (0.17.0 release candidate, macOS arm64) |
| Cause | A default is lowered while the compiler still points at the literal that left the field out. The `{..}` of the default was taken for that literal, so it was filled with the same default again, without end |
| Fix | A map literal is held to a record only when the record was noted at its own place (`src/compiler.rs`, `untyped_map`) |
| Test | `tests/live_components.rs::a_component_starts_with_the_entries_it_names`, in the same file and an exported one, VM and built program. It failed before the fix |

Parity: 07-006 (component defaults). The other rows ticked with it need kscript-libraries 205: 06-107, 07-028, 07-037, 07-045, 07-050, 07-060, 07-082.

Ran on macOS arm64: `cargo test --locked --features host --test it -- live_components:: empty_defaults component_` (82 passed). Linux and Windows not run here.
