# Exported components

| Change | Detail |
|---|---|
| `export component Card` | Another file uses the state type, `Action`, `apply`, `view`, `dispatch` and the actions. A `fn` stays `KS_PRIVATE` |
| `cards.Card.Action.add`, `models.Book.Field.title` | An enum an imported block declares is an expression |
| Editor | A component's fields, computed values and header types resolve in its methods. `Card.add` and `Card.Action.add` resolve across files. A computed value, a component and a type its headers name rename everywhere |
| ⚠️ Editor | A component's fields, methods and inputs no longer offer rename: they are also state keys and posted names |

[Rules](../docs/language.md#components-in-other-files). Check: `cargo test --locked --all-features --test component_actions --test lsp`. Not built: model and job contracts, validation previews (step 10).
