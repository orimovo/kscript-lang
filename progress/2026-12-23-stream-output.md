# Programs print while they run

Unreleased, every profile; runtime change, fourth part of the [memory budget](2026-12-23-memory-budget.md). A program ended with `KS_RESOURCE_LIMIT` after 1 MiB of output, and nothing was seen before the end ([rules](../docs/language.md#output)).

| ⚠️ Changed | Before | Now |
| --- | --- | --- |
| Script, `--native`, `--fast` | Printed at the end | Printed while it runs, no limit |
| A run that fails | Printed nothing | What it printed first is there |
| JSON result past 1 MiB | Failed | The last 1 MiB, and `omittedBytes` |
| Other workers | Printed nothing | Print as well |
| A failed script without a terminal | JSON diagnostics on standard output | On standard error once the program has printed something, else unchanged |
| Nobody reads the output | A panic at the end | `KS_IO`, exit code 3. A service drops the output and goes on |

Check: `cargo test --features host,fast-build --test echo`.
