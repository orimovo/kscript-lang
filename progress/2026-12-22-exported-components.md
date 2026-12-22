# Exported components

| Change | Detail |
|---|---|
| `export component Card` | Another file uses the state type, `Action`, `apply`, `view`, `dispatch` and the actions. A `fn` stays `KS_PRIVATE` |
| `cards.Card.Action.add`, `models.Book.Field.title` | An enum an imported block declares is an expression |
| `view Page(card: cards.Card)` | A view takes the state of an imported component or model |
| Exposure | A model stays unexposed when its library also takes methods. Before, a route could return it |
| Editor | A file that mixes exported and private components keeps completion and rename. A component's fields, computed values and header types resolve in its methods. `Card.add` and `Card.Action.add` resolve across files. A computed value, a component and a type its headers name rename everywhere |
| ⚠️ Editor | A component's fields, methods and inputs no longer offer rename: they are also state keys and posted names |

[Rules](../docs/language.md#components-in-other-files). Check: `cargo test --locked --all-features --test component_actions --test lsp`.

| Known gap | Today |
|---|---|
| Rename of a type used as `list<cards.Card>` or as an `export view` parameter | Refused whole, no edit |
| `component B(parent: cards.Card)` | `KS_PRIVATE`. A header names components of its own file only |
| `component A(parent: A)` | `KS_RESOURCE_LIMIT` instead of a clear message |

Not built: validation previews (step 10). Independent security review: two rounds, both findings fixed with regressions. macOS only.
