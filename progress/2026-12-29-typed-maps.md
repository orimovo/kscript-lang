# Typed maps

`map<V>` is a map with text keys and values of `V`, wherever `list<T>` goes, by decision of the user ([rules](../docs/language.md#typed-maps)). A bare `map` is unchanged, and no program that compiled before changes its meaning, as `map<` was `KS_SYNTAX`. This closes parity row 01-127: `map<Contract>` holds different structs.

A map written out is checked value by value when the program compiles. Any other value is checked where it enters. `map<int>` and other core values are checked by the type text, as `list<int>` is. A declared type goes through a `dict` rule, the counterpart of the `list` rule, so images and native builds carry nothing new. A failing value is named by its place (`[1]`), because a path never carries input and a key is input.

Also changed: `get` on a typed map is `V?`; `m.k`, `m["k"]` and the value of `for key, value` are `V`; a `map` in a list keeps its type when read by index; a route's client type and `.schema` name the values (`additionalProperties`).

Gaps: a `set` or a `type` made on a map, a map read from a form, and a list of lists of a declared type inside generics (as before).

Checks, Linux x64: `cargo test --features lsp,host,fmt,mcp --test it` for `typed_maps`, `records`, `generics`, `completion`, `model_exposure`, `lsp`, `language` and the other modules of the compiler; clippy with and without those features. macOS and Windows were not run.

Size, open: the production command grows from 2,972,768 to 2,984,976 bytes (+12,208), local builds with the release flags of CI, after a trim of 3.9 KB (one walk over the values of a map, one maker of the list and map rules, one parser branch). That is 8,976 bytes over `cli_bytes` (2,976,000), which is unchanged, so the budgets job is expected to fail until the size is trimmed or the ceiling is decided.
