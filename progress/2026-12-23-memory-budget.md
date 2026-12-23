# One memory budget for the process

Unreleased, every profile; runtime and CLI change, security-relevant, first of five parts. `--memory 64MB` sets a budget the whole process stays inside. Without it: the container's limit less a fifth and at least 12 MB, else 512 MB and at most half of the machine ([rules](../docs/security.md#memory-budget)). A program that takes more than its part ends with `KS_MEMORY`, which no `catch` sees, and the other requests go on. The limits on single values are unchanged.

| Measured (Linux arm64 containers, built applications run as deployed) | Result |
| --- | --- |
| [Soak](../tools/soak.py), four workers, 40 rounds, `--native` and `--fast`, in 128, 64, 32 and 28 MB | 0 OOM kills. Every small, slot, process and WebSocket request answered, every greedy one failed alone. Memory at rest settles at 13 to 24 MB |
| Before this change, 128 MB | killed by four 80 MB requests |
| Smallest container that starts and serves | 28 MB. At 27 MB it refuses with `KS_MEMORY_BUDGET`. With less kept back, 24 MB was killed after 5 to 8 rounds |
| Instructions, [profiler](../tools/pr_profile.py) | check +3.3% and +4.4%, run +1.4% and +2.4%. The gate is 10% |
| Production CLI, x64 musl | 2,810,704 to 2,860,816 bytes of 3,000,000 |

| Found by review, now a regression in `tests/memory.rs` or `memory::tests` | Fix |
| --- | --- |
| Replies, process output and socket messages were charged to the wrong thread, so long-lived services slowly lost their budget | One exact total for the process. Each run starts from zero |
| The slot store kept up to 64 MB whatever the budget | An eighth of the budget, and it goes first |
| Checking types of nested lists took 10 MB between two checks, `toJson` of control characters 9 MB | A check for each element, and `toJson` stops at its limit |
| Many small blocks: the allocator kept freed pages and holes that no count shows, and a 128 MB container was killed by ordinary requests | A run that borrows looks at what the process really occupies |

Reproduce with `cargo test --features host,fast-build --test memory`, and the first row with `tools/soak.py`, which needs Docker. One new crate, [`meter`](../meter/src/lib.rs), holds the only unsafe code ([decision](../docs/compiler.md#why-the-first-frontend-uses-rust)).

Next: wait for memory instead of failing, sockets held to the budget, streamed output for long runs, the soak in CI.
