# Component defaults with a map or record: overflow, order and circles

| Seen | Cause | Fix |
| --- | --- | --- |
| `settings: map = {sort: "name"}`: `check` passed, `run` overflowed the stack (0.17.0) | A default's `{..}` was taken for the literal that left the field out, and filled with itself | A map literal is held only to a record noted at its own place |
| A record default filled `col: 7` or not by what else the file held | The record was noted after the default was built | `default_argument` notes it first |
| A default that leads back to itself (`Board?`, `list<Board>`, two components) overflowed in `check` | No bound | One bound in `default_argument` for every default: circle `KS_DEFAULT`, too deep or too many `KS_LIMIT` |
| A circle from an imported file named the using file | The mistake took the module being compiled | It names the file that wrote the default |
| An unused one was not told | Nothing built it | A record default is built once at its declaration and dropped |

⚠️ Behaviour change: a broken record default in a component that nothing uses is now a `check` mistake.

Tests, `tests/live_components.rs`: `a_component_starts_with_the_entries_it_names`, `a_default_is_the_same_in_any_order` (24 orders), `a_default_that_leads_back_to_itself_is_named`, `defaults_that_fill_defaults_end`. Each failed before its fix.

Not changed: `place: Other = {}` (an empty literal as a component field default) takes no defaults and fails at run, as in 0.17.0.

Parity: 07-006. The other rows ticked with it need kscript-libraries 205: 06-107, 07-028, 07-037, 07-045, 07-050, 07-060, 07-082.

Ran on macOS arm64: `cargo test --locked --features host --test it -- live_components:: empty_defaults component_ default settings models` (170 passed), clippy as CI, the library component, board, visit and README tests with this build. Command without features: 2,524,560 bytes. Linux and Windows not run here.
