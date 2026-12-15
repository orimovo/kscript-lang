# Performance and fair comparisons

[Plan](../README.md) · [Compiler](compiler.md) · [LLM evaluations](llm.md)

## Preliminary local observation

Linux x86-64, existing [benchmark runner](https://github.com/orimovo/kscript/tree/master/benchmarks), best of three end-to-end processes including startup. The local .NET Release build reported 0.1.0 and was not tied to a verified release. The installed 0.48.0 CLI rejected three examples from the newer checkout. Go was unavailable. These observations motivate a reproducible baseline and cannot establish competitive rankings.

| Workload | Local KScript | PHP 8.4.22 CLI | Node.js |
| --- | ---: | ---: | ---: |
| Hello | 296 ms | 51 ms | 35 ms |
| Fibonacci | 839 ms | 120 ms | 45 ms |
| Integer loop | 446 ms | 184 ms | 151 ms |
| Maps | 968 ms | 135 ms | 185 ms |

## Measurement plan

1. Pin source and fixture revisions, compiler and runtime versions, dependencies, OS, CPU, memory, power settings and build flags. Include current released KScript on matching inputs, the candidate VM and native builds, Go, PHP, Node and appropriately configured Laravel. Record missing tools as unavailable.
2. Verify output, status, precision, error behaviour and side effects before timing. Use equivalent security settings. Separate build, cold process, warm steady state and long-running server results. Time compiler and installer overhead independently.
3. Run repeated interleaved rounds on dedicated machines, starting with 30 process samples. Report median, p95, spread, peak RSS, allocations and artifact bytes. For servers use a separate load generator, warm-up, fixed concurrency levels, throughput, p50/p95/p99 latency and error rate. Record raw results and commands.
4. Cover recursion, loops, strings, lists, maps, sieve, JSON, files, money, native validation, package resolution and compiler latency. Compare HTTP JSON, templates, database CRUD, authentication, upstream latency and the issue tracker. Separate minimal servers from framework comparisons.
5. Gate deterministic allocation and code-size budgets on PRs. Confirm timing regressions on dedicated hosts. Start investigation at a repeatable 10% regression exceeding normal variation. Require justification, reviewer and expiry for a budget change.

## Aspirations to validate

| Metric | Initial target |
| --- | --- |
| Native hello process | Median below 10 ms on each named reference host |
| Idle minimal CLI | Below 10 MiB resident memory with measurement method recorded |
| Native integer workload | Median runtime at most 1.2 times equivalent optimised Go |
| Web application | Compare sustained requests per second at equal p99 latency and error limits |
| Distribution | Standalone CLI executable without separately installed language runtime |

Publish results by platform and workload including losses. Revisit targets after baseline measurement. Security checks, numeric correctness and API behaviour remain enabled.
