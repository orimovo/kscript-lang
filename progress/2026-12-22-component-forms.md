# Component forms

| Change | Detail |
|---|---|
| `<form on:submit={name}>` | Writes the POST method, the library's hidden fields and the action. `Name.view` and `Name.dispatch` then take the key |
| `Name.apply` | Its `Validation` lists each refused input in `errors` |
| `int` action inputs | Accept canonical decimal text from a form |

[Rules](../docs/language.md#forms-and-inputs). Check: `cargo test --locked --all-features --test component_actions --test lsp`. Not built: `on:click`, `bind`, `computed`, exported components, model and job contracts.
