# Faults before the move

Found while converting the C# samples, sorted by the design owner.

| Row | Fault | Now |
| --- | --- | --- |
| B-30, B-51 | `lines()` of a text that ends in a line break gave one empty line too many | A line break at the very end makes no extra line |
| B-6 | A `catch` of a name that nothing declares or throws said nothing | `check` warns with `KS_CATCH_UNUSED` |
| A-83 | `tidy:` with an imported function | Already works since #997, checked here with both import forms |

⚠️ `"a\n"->lines()` was `["a", ""]` and is now `["a"]`.

Not in this change: C-30 (defaults of an exported model) and B-65 (the message that should name `->toJson()`).

Check: `cargo test --locked --features host,ide,fast-build --test it -- faults_before methods::`.
