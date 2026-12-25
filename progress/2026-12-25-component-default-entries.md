# Component defaults with a map or record: overflow, order and circles

| Seen | Cause | Fix |
| --- | --- | --- |
| `settings: map = {sort: "name"}`: `check` passed, `run` overflowed the stack (0.17.0) | A default's `{..}` was taken for the literal that left the field out, and filled with itself | A map literal is held only to a record noted at its own place |
| A record default filled `col: 7` or not by what else the file held | The record was noted after the default was built | `default_argument` notes it first |
| A default that leads back to itself (`Board?`, `list<Board>`, two components) overflowed in `check` | No bound | One bound in `default_argument` for every default: circle `KS_DEFAULT`, too deep or too many `KS_LIMIT` |
| The same through a branch, a call, a nested map or a constructor still overflowed | The bound looked only at direct maps and lists | Every filled default passes the bound, and it counts the expressions and maps being built |
| A circle from an imported file named the using file | The mistake took the module being compiled | It names the file that wrote the default |
| An unused circle was not told | Nothing built it | `check_circle` reads the literals at the declaration and builds nothing |
| In review only: defaults with a function, const, enum, struct or component failed `check` | The declaration was built where those names are not bound | Nothing is built at the declaration |

⚠️ Behaviour changes from 0.17.0:

- `opts: map = {opts: 1}` beside a field `n` printed `{n: 4, opts: 1}`, and now prints `{opts: 1}`.
- Defaults that fill defaults past the limit are `KS_LIMIT`. A circle overflowed 0.17.0, also where nothing used it.

Tests, `tests/live_components.rs`: `a_component_starts_with_the_entries_it_names`, `a_default_with_names_in_it_still_runs`, `a_default_is_the_same_in_any_order` (24 orders), `a_default_that_leads_back_to_itself_is_named`, `defaults_that_fill_defaults_end`. Each failed before its fix.

The limit is set by the debug build, where a nested call takes about 54 KB of stack in the compiler and 4 KB in release.

Not changed: `place: Other = {}` (an empty literal as a component field default) takes no defaults and fails at run, as in 0.17.0.

Parity: 07-006. The other rows ticked with it need kscript-libraries 205: 06-107, 07-028, 07-037, 07-045, 07-050, 07-060, 07-082.

Ran on macOS arm64: `cargo test --locked --features host --test it -- live_components:: empty_defaults component_ default settings models` (171 passed), clippy as CI, the library component, board, visit and README tests with this build. Command without features: 2,524,576 bytes. Linux and Windows not run here.
