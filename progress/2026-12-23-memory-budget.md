# One memory budget for the process

Unreleased, every profile; runtime and CLI change, security-relevant, first of five parts. `--memory 64MB` sets a budget the whole process stays inside. Without it: 80% of the container's limit, else 512 MB and at most half of the machine ([rules](../docs/security.md#memory-budget)). A program that takes more than its part ends with `KS_MEMORY`, which no `catch` sees, and the other requests go on. The limits on single values are unchanged.

| Measured (Linux arm64 container, revision of this entry) | Result |
| --- | --- |
| Four 80 MB requests on four workers in 128 MB, beside 800 small ones | 0 OOM kills, all small ones answered. Before: killed |
| Smallest container that starts and serves | 20 MB. At 16 MB it refuses with `KS_MEMORY_BUDGET` |
| Instructions, [profiler](../tools/pr_profile.py) | check +0.9% and +1.3%, run +0.4% and +1.4%. The gate is 10% |
| Largest single operation between two checks | 2.9 MB |
| Production CLI, x64 musl | 2,810,704 to 2,855,792 bytes of 3,000,000 |

Reproduce the first row with `cargo test --test memory --features host`, which uses small budgets on any system. One new crate, [`meter`](../meter/src/lib.rs), holds the only unsafe code ([decision](../docs/compiler.md#why-the-first-frontend-uses-rust)).

Next: wait for memory instead of failing, sockets inside the budget, streamed output for long runs, a soak test in CI.
