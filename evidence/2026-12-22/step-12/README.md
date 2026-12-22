# Step 12 results, 22 December

[Harness and method](../../../benchmarks/evaluation/README.md). Compiler sources are those of `main` at `f2bdd0af40f3`. [Model trials](#model-trials) ran the same day, with limitations. One shared macOS arm64 laptop, not a dedicated machine.

| File | Holds |
| --- | --- |
| [results.json](results.json), [summary.md](summary.md) | Three rounds of processes and the issue report, and the target matrix |
| [first-attempt.json](first-attempt.json) | An earlier full series on a busier host (load 6.5). Its emulated row failed |
| [tracker.json](tracker.json) | The step 10 issue tracker |
| [parallel.json](parallel.json) | The step 11 parallel reads |
| [tasks.json](tasks.json) | Public task validation |
| [ci.json](ci.json) | [CI run 51180712941](https://github.com/orimovo/kscript-lang/actions/runs/51180712941): jobs and budgets |

## Unsuccessful and blocked

| What | Outcome |
| --- | --- |
| Model trials of the `quickstart` condition | Not run |
| CI on `f2bdd0a` | **failure**: one Redis parallel-reads test on Ubuntu. 150 local runs passed. [CI-REDIS-1](../../../SCRATCHPAD.md) |
| Emulated Linux run, first series | Harness defect (Docker warning read as output). Fixed and rerun |
| `--condition quickstart` with a production CLI | Harness defect: every KScript trial would have failed without a model being asked. Now stops at once |
| Linux app build from macOS | `KS_USAGE`: `--target` needs a Linux x64 host |
| `kscript run FILE --locked --connect ADDR` | `KS_GRANT`. `--locked` must come last, already [CLI-1](../../../SCRATCHPAD.md) |
| Linux, Windows or arm64 timing by this harness | Not run: no such machine |

## Processes

Median of three round medians, 30 launches each. Ratios below 1 mean KScript is faster. ⚠️ Both text workloads are a clear loss against Go.

| Workload | Go ms | VM ms | Standalone ms | Standalone / Go |
| --- | ---: | ---: | ---: | ---: |
| startup | 5.08 | 3.49 | 3.31 | 0.65 |
| square_100000 | 4.69 | 3.33 | 3.25 | 0.69 |
| square_1000000 | 4.49 | 3.31 | 3.13 | 0.70 |
| text_100000 | 5.52 | 24.15 | 21.37 | 3.87 |
| recurrence | 4.97 | 4.01 | 3.60 | 0.73 |
| text_varying | 6.72 | 29.44 | 24.99 | 3.72 |

PHP is not installed here.

## Issue report over loopback

| Engine | Median µs, range over routes and rounds | Largest RSS KiB |
| --- | ---: | ---: |
| KScript standalone | 1 client 192 to 247, 8 clients 1160 to 1176 | 3216 |
| KScript VM | 1 client 189 to 243, 8 clients 1160 to 1180 | 11160 |
| Go | 1 client 186 to 192, 8 clients 1179 to 1197 | 18200 |

Medians are close across engines, so the client and loopback probably dominate. Do not rank the engines by these. p99 and each round are in [summary.md](summary.md).

## Issue tracker

End-to-end check **passed** (authorised edit, denied edits without effects, outbox delivered once), with libraries `ec2ff47` and SQLite. Signed-in page reads, 5 rounds of 100, one client. Load average 3.7 to 3.5.

| Page | Mode | Median µs | p95 µs | Median of each round |
| --- | --- | ---: | ---: | --- |
| form `/issues/7` | standalone | 386 | 643 | 571 · 388 · 379 · 384 · 377 |
| component `/cards/7` | standalone | 407 | 438 | 405 · 406 · 403 · 412 · 408 |
| form `/issues/7` | vm | 380 | 588 | 409 · 385 · 375 · 374 · 377 |
| component `/cards/7` | vm | 399 | 431 | 399 · 404 · 397 · 401 · 397 |

## Parallel reads

Four Redis reads against a fake with a fixed delay, median of 15. Times include process start. Load average 3.5 to 3.3.

| Reply delay ms | Mode | In order ms | Block ms |
| ---: | --- | ---: | ---: |
| 0 | vm | 12.6 | 9.8 |
| 0 | standalone | 10.9 | 7.9 |
| 5 | vm | 40.4 | 19.1 |
| 5 | standalone | 38.0 | 15.3 |
| 20 | vm | 115.1 | 40.9 |
| 20 | standalone | 110.7 | 35.4 |

## Platforms

| Target | On this Mac | CI for `f2bdd0a` |
| --- | --- | --- |
| macOS arm64 | CLI and app built and run | `frontend` 4 of 4 passed, `package-macos` success |
| Linux x64 (musl) | Cross-built, `run` of the smoke program passed **emulated**. App build refused | `package` success, `performance` success, `profile` success, `frontend` 3 of 4 passed |
| Windows x64 | Not tested | `package` success, `frontend` 4 of 4 passed |
| Linux arm64 | Not tested | Not in CI. Archives are in [v0.13.0](https://github.com/orimovo/kscript-lang/releases/tag/v0.13.0), an older commit |
| macOS x64 | Not tested | Same |
| Windows arm64 | Not tested | Same |

CI budgets: 0 of 90 metrics over. Linux x64 production CLI 2,814,664 of 3,000,000 bytes (local cross build 2,810,704). CI also built and tested, but this report holds no CI latency comparison with Go.

The [nightly competition run](https://github.com/orimovo/kscript-lang/actions/runs/51036916369) compares Linux x64 with Go and PHP on an older commit (`5829f0e`). Its artifact was not downloaded.

## Coding tasks

| Set | Starter fails and reference passes |
| --- | --- |
| Public, KScript and Go | 10 of 10 |
| Held-out, outside the repository | 10 of 10 |

Held-out set digest (SHA-256 over per-file digests): `f0371f4423b0bdc7e3dea43aa16a72947a66d87a02511eb6a5eb035e7d79f699`.

## Model trials

One attempt per task. [model-trials.json](model-trials.json) holds each result and the public solutions.

| Hidden check passed | KScript | Go |
| --- | --- | --- |
| Public | 3 of 5 | 5 of 5 |
| Held-out | 3 of 5 | 5 of 5 |

Failed, all KScript: public issue-crud, public queue-retries, heldout issue-crud, heldout queue-retries. Two of these went over the repair limit (edited after the fourth check) and fail either way.

Limitations:
- A Claude Code subagent (`sonnet` alias) wrote the solutions, not the harness `--agent` command. Graded with the harness `hidden_check`.
- Four agents took five tasks each, so attempts are not independent: what one task taught carried to the next.
- Not blind: every agent started with this repository's AGENTS.md and a notes index loaded, which mention KScript features.
- Each agent was told, not forced, to stay in its task folders. Each listed its own group folder once.
- One attempt per task (the harness default is five). Too few to rank.
