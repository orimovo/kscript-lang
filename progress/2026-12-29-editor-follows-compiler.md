# The editor reads declarations and words as the compiler does

29 December · Editor · four defects found in the design round, no language change.

| Before | Now | Test |
| --- | --- | --- |
| Move type left the `///` documentation behind when an attribute followed it, and the attribute too | The declaration moves with the comments and attributes directly above it | `lsp::move_type` |
| Route segment types offered a type made on a list or a mapping, and left out enums | The offer follows the compiler: text, numbers, types made on them, enums without payloads and models | `route_segment_types_are_those_that_the_compiler_takes` |
| `match`, `parallel`, `spawn` and `await` had no keyword colour | They have it where an expression starts with them, and stay names elsewhere | `words_that_start_an_expression_are_keywords` |
| An exported add-on that was not imported had no import fix, though the compiler says to import it | The fix is offered for a name after `->`. Completion elsewhere does not offer add-ons | `an_unimported_add_on_has_an_import_fix` |

A segment type made on a type of another file is still offered without reading
that file.

## Checks

On Linux with all features: the `lsp::` integration and unit tests, Clippy with
and without all features, `python3 -B tools/check.py`.
