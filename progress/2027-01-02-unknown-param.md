# A doc comment that names a parameter there is not

`/// @param whom` on `fn greet(who: string)` passed `check` without a word (part of B-8, rule C7). It is a warning, `KS_DOC`, which a project can switch off. A line `- whom: ..` was an error before and still is. A `@param` inside a ``` fence of a comment is not read, and `{type} name`, `[name]` and `name?` are read as the name.

Not done here: `throw` of an error name that nothing declares is not warned of. Such a name is allowed, and no ruling asks for it.

Checks: `doc_params::`, `docs::`, `lint::`, `lsp::`.
