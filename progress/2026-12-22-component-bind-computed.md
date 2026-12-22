# Bound inputs, clicks and computed values

| Change | Detail |
|---|---|
| `bind={title}` | Names an input of the form's action, checked while compiling. A form binds every input or none |
| `on:click={clear}` | The planned spelling of `on={clear}` |
| `computed caption(): string` | A derived read for the markup. Effects and cycles are `KS_COMPUTED` |

[Rules](../docs/language.md#bound-inputs-clicks-and-computed-values). Check: `cargo test --locked --all-features --test component_actions --test lsp`. Not built: exported components, model and job contracts, validation previews (step 10).
