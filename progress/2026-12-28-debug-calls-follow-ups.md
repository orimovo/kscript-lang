# Follow-ups to calls while paused (14-047)

- A `throw` in a function value that a map holds says "Nothing is thrown while paused.", as one written in the question does.
- An inner function is looked up by the paused place, so one of the same name in a function above is not taken.
- Tests for function values in a map: print, kept value, reveal, host read and host read in a later entry of `parallel`.

Checked: `cargo test --test it -- debug::`, `tools/check.py`, clippy and the warnings gate.
