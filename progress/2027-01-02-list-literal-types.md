# A written list has the type of its items

B-20: `[1]->f(by: 3)` was `KS_LABEL`, `This method takes positional values`, because a list written in the program had no item type and so no `self: list<int>` function matched it. A literal with one type of item now finds such a function where it is used directly or held by a `let` or `const`. A `var` is told to write the type.

Less than the ruled rule, on purpose. Giving the literal the type `list<int>` everywhere made the released `kscript/pdf` fail `check`: a `?:` between a `let` of texts and written lists became `any`. So the type is noted beside `list` and read only to find a method of your own that asks for exactly it. A function that takes a plain `list`, of the file or of an import, keeps the call, so a library that adds a method for `list<int>` takes nothing over. Nothing that passed before is refused or calls another function. The rest of the rule belongs with the `check` parts that need the type.

Checks: `list_literals::`, `language::`, `lint::`, `methods::`, `refinements::`, `lsp::`.
