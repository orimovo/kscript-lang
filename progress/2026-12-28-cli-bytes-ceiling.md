# Production CLI ceiling raised for 0.20.0

- `cli_bytes` in benchmarks/budgets.json goes from 3,000,000 to 3,005,416, the size the release run measured (GNU host, run 52409603300). Nothing else changes. The musl build measured 2,956,856.
- Under the user's rule that a budget goes up only as far as measured, to trim after.
- Follow-up: trim at least 5,416 bytes and put the ceiling back. docs/performance.md still gives 3,000,000 as the fixed figure.
