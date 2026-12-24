# Evidence

Raw observations that current documents or tests cite. Other captures are retired; git keeps them at [624c124](https://github.com/orimovo/kscript-lang/tree/624c124/evidence).

| File | Used by |
| --- | --- |
| [2026-12-15/preview4/epyc.json](2026-12-15/preview4/epyc.json) | Agent tests in `benchmarks/test_agent.py` |
| [2026-12-16/results.json](2026-12-16/results.json) | [Latest results](../docs/performance.md#latest-results) |
| [2026-12-17/opt-level-panic.json](2026-12-17/opt-level-panic.json), [runtime-source-pack.json](2026-12-17/runtime-source-pack.json), [vm-abort-vs-unwind.json](2026-12-17/vm-abort-vs-unwind.json) | [Production CLI size](../docs/performance.md#production-cli-size-opt-level-and-panic-strategy) |
| [2026-12-21/step-12-baseline/summary.md](2026-12-21/step-12-baseline/summary.md), [results.json](2026-12-21/step-12-baseline/results.json), [tasks.json](2026-12-21/step-12-baseline/tasks.json) | [Step 12 baseline](../docs/performance.md#step-12-baseline) |
| [2026-12-22/step-12/](2026-12-22/step-12/README.md) | [Step 12 runs](../docs/performance.md#step-12-runs) |
| [2026-12-22/cli-trim.json](2026-12-22/cli-trim.json) | [CLI trim](../docs/performance.md#trimming-the-cli-without-slowing-it) |
| [2026-12-24/request-instructions.json](2026-12-24/request-instructions.json) | [Small requests](../SUGGESTIONS.md#10-do-no-work-that-a-small-request-does-not-need) |

New captures go under `evidence/YYYY-MM-DD/` with a descriptive name and a link from the document that cites them. Use synthetic data only.
