# Native programs build their type rules once

Unreleased, native builds. A program built with `--native` made its table of type rules (`type Name with [..]`, structs and unions) again for each request. It now makes one when the first request starts and every worker reads it.

| Issues application, x64 musl, per request | Before | After |
| --- | ---: | ---: |
| JSON, instructions | 319,449 | 266,375 (−16.6%) |
| HTML, instructions | 410,615 | 358,952 (−12.6%) |
| Template, instructions | 1,164,109 | 1,115,460 (−4.2%) |
| Allocations, each route | | 68 fewer, 5,206 bytes |
| Executable | 2,235,784 bytes | 2,233,800 bytes |

Server CPU for JSON fell from 145 to 132 µs. On the other two routes the change is within the noise of a shared runner.

⚠️ The table now counts towards the process's [memory budget](../docs/security.md#memory-budget) and no longer towards each request. Its size is fixed by the program.

Checks: `cargo test --features host --test native_rules`, `cargo test --features host --test memory`.
