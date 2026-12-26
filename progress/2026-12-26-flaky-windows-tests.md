# Two flaky Windows tests

Tests only. The product behaves correctly in both.

| Test | Cause | Change |
| --- | --- | --- |
| `debug::protocol::a_running_script_pauses_and_takes_new_breakpoints` (windows-2022 shard 3) | The pause could arrive before the loop, on line 1 or 2 | The loop prints once and the test waits for it before it asks to pause |
| `test_every_embedded_runtime_runs` (package-install, windows-2022) | Windows still held `web300000.exe` when the folder was removed (`WinError 32`) | The test removes each server program after it ends, with 50 tries of 0.2 s |

Check: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- debug::protocol::a_running_script`. It passed 30 times in a row on macOS. The package test needs the release assets and Windows, so only CI shows it.
