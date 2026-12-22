# Component form targets

No component can hold `formaction`, `formmethod` or `<base>`, with or without actions. They could send a form's token to another site or put it in the address. A plain `view` is unchanged.

[Rule](../docs/language.md#forms-and-inputs). Check: `cargo test --locked --all-features --test component_actions --test component_block`.
