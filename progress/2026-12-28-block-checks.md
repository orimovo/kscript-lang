# Two checks of csv and yaml blocks

`check` reports a `csv` block with an unpaired quote and a `yaml` block that indents an entry with a tab (parity 03-099, developer command). Both are certain: no reader accepts either. The full formats are read by `kscript/convert`, which `check` does not run; that waits for 04-007.

A package's standard can no longer switch off `KS_BANNED` (01-116).

Checks: `cargo test --test it lint::`.
