# The warning for routes that change data

- Only a handler with an `auth.User` parameter counts as protected. Using `auth.browser` no longer does.
- A protected handler that never looks at its user gets "Everybody signed in can change the data".

Checked: `cargo test open_routes`, `--test it -- make`, `tools/check.py`, clippy and the warnings gate.
