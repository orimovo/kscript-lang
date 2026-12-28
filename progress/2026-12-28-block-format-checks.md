# Broken csv and yaml blocks

Row 03-099 works. `check` now also reports a stray quote or a control character
in a csv block, and an unclosed bracket, a second `: ` or a repeated key in a
yaml block. Only what the readers of kscript/convert refuse with any setting is
reported. Tests: tests/lint.rs.

These are in `check`, a developer command: a built program does not change.
