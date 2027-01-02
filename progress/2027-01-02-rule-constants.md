# A type rule names a constant

Milestone: type rules (A-135, B-36). Rule: native-types.md, A constant by name.

Changed: `min`, `max`, `pattern`, `oneOf` and `not` take the name of a const, one above the type or an imported one. It is read from the source while compiling, so nothing runs. Before, only `min` and `max` took a local int const. Gap B-36 is closed, and A-135 is left for rules on a parameter type.

Open: a `money` or `duration` bound by name, and a const made by a calculation.

Check: `cargo test --locked --features host --test it -- rule_constants`.
