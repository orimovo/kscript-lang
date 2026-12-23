# Requests wait for memory

Unreleased, every profile; runtime change, second part of the [memory budget](2026-12-23-memory-budget.md). A request that needs more than is free waits for others to end instead of failing ([rules](../docs/security.md#memory-budget)).

| Case, built application and VM | Result |
| --- | --- |
| Eight clients at once, each request holds 17 MB, `--memory 64MB --workers 4` | All 80 requests answered. With the first part alone, later ones failed |
| A request that waits until its time is over | 503 with `Retry-After` |
| Two requests that each fit alone but not together | The older is answered. The younger gets 503 with `Retry-After` |
| A request larger than the budget | Fails at once, no wait |

Checks: `cargo test --features host,fast-build --bin kscript memory`, `cargo test --features host,fast-build --test memory`.

⚠️ A waiting request keeps its worker. 
