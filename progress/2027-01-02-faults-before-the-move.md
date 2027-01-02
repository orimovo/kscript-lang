# Faults before the move

Found while converting the C# samples, sorted by the design owner.

| Row | Fault | Now |
| --- | --- | --- |
| B-30, B-51 | `lines()` of a text that ends in a line break gave one empty line too many | A line break at the very end makes no extra line |
| B-6 | A `catch` of a name that nothing declares or throws said nothing | `check` warns with `KS_CATCH_UNKNOWN`. It says nothing of a name that stands as a text in the project, and `kscript.json` can switch it off |
| B-65 | `->json()` and `->to_csv()` were unknown methods with no word of what to write | The message names `->parseJson()` for a text and `->toJson()` for another value, or `encode` of `kscript/convert` |
| C-30 | A model default could not be a bare enum member, and `[]` was refused as "a constant of a module" | A bare member works; `[]` and `{}` are still refused in a model, and the message says the column rule. A settings block and a struct keep theirs |
| A-83 | `tidy:` with an imported function | Already works since #997, checked here with both import forms |

⚠️ `"a\n"->lines()` was `["a", ""]` and is now `["a"]`.

Check: `cargo test --locked --features host,ide,fast-build --test it -- faults_before methods::`.
