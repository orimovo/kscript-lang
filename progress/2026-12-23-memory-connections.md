# The host reads requests and sends replies

Unreleased, every profile that serves; runtime change, security-relevant, third part of the [memory budget](2026-12-23-memory-budget.md). Workers only run programs now. The host accepts connections, reads whole requests and finishes replies ([rules](../docs/processes.md#server-sockets)), and what it keeps for clients is part of the budget.

| ⚠️ Changed | Before | Now |
| --- | --- | --- |
| Clients that send or read slowly | Each held a worker for up to 5 s | They hold none |
| Past the per-address limit | 503 at once | Waits up to 5 s for a place, then 503 with `Retry-After` |
| Limit on a loopback listener | 16, for all clients of a proxy together | 256 unless `--socket-per-ip` says otherwise. Public listeners keep 16 |
| Open sockets | Counted with requests | Counted beside them |
| A program that fails before it answers | The connection closed | 500 without a body |
| Data waiting in either direction | Up to 32 MB, whatever the budget | An eighth of the budget, at most 32 MB |
| Waiting for a place, and replies the host sends | No such lists | 128 each, so all totals fit in 1024 descriptors |
| Programs that wait with a delimiter of their own | Could change it between requests | One delimiter for the process, else `KS_STREAM` |

| Measured | Result |
| --- | --- |
| Soak on Linux arm64, 28 and 64 MB, four workers, `--native` and `--fast`, with 96 slow clients in every round | 0 OOM kills. Every small, slot, process and WebSocket request answered |
| Requests per second, macOS, `socket.next` application, 4 workers | 1 client 640 to 3,000, 8 clients 1,900 to 3,300 before and 6,000 now |
| The same, `http.receive` application | 8 clients unchanged at 6,200 to 6,600. ⚠️ 1 client 4,600 to 2,800: about 0.13 ms more for each request |

Checks: `cargo test --features host,fast-build --bin kscript sockets`, `--test memory --test sockets`, `tests/attacks/attacks.py`, `tools/soak.py`.

Not covered: Windows and x64 at run time beyond CI. What the system buffers for sockets is counted only in cgroup v2 containers.
