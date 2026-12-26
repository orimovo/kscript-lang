# A route may take longer: `->timeout` (A6)

Rows 06-069 and 15-094. `post("/report", make)->timeout(30s)`, at most 15m, 5 s stays the default.

| Rule | Where | Test in `tests/long_routes.rs` |
| --- | --- | --- |
| Only the compiler emits `hostExtend`, after the route and its guards | `compiler/scoped.rs` | written time, once, at most 15m |
| Only the application's own `->timeout` on `kscript/routes` counts; in a package it is a build error | `compiler/scoped.rs` | two package tests |
| Such a program serves with 2 workers; a written `--workers 1` is refused | `system.rs` | refused at start, built program |
| Long requests never take the last worker: 503 with `Retry-After` | `sockets.rs`, `system.rs` | two long and one short |
| The longer time only for a request that is all in; what comes behind it is read and dropped | `system.rs` | sent more and left, all in only |
| A visitor who left ends the request: waits look every 100 ms | `system.rs`, `process.rs`, `service.rs` | frees the worker |
| Once the answer is out, a closing client stops nothing | `system.rs` | work after the answer |
| The limit per address counts a long request | unchanged | limit for each visitor |

- ⚠️ A program with such a route follows the rules of `--workers 2`: no file, network or process use before a request.
- ⚠️ A client that half-closes after its request counts as gone on a long route.
- `client.get` in a page still allows no more than 5 s.
- Served memory without such a route, median of 5, 100 requests, macOS arm64: 9536 KiB before (the `feat/a6-requests` build), 5184 KiB after; with the route 5248 KiB. The two builds differ by more than this change, so read it as "no growth".
- Library half: `modifyTimeout` in `kscript/routes`.
- Security read wanted: request handling, the deadline and the workers.
