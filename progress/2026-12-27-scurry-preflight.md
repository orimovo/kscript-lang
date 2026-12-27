# Preflight host archives

Milestone 0, mandatory queue tests. Same-repository PR pushes prepare Linux and macOS host archives for verified reuse on the queue or a manual branch run. Every worker still executes its assignments. The only source exception is generated site translations. Check [CI/CD](../docs/ci-cd.md) for the fallback and release boundaries.

Reconciled main's eight-way Windows host planner, six Linux default partitions, separate native attack entries, Linux and Windows ThinLTO and macOS developer profile. The expanded compatibility matrix already splits the queues and rest scripts across five and six lanes. Keep a single matrix include list and check it against the lane map.

Local checks passed with `actionlint`, `python3 -B tools/check.py` (328 tests, 37 skipped) and `python3 -B -m unittest tools.test_archives` (11 tests). Hosted PR uploads, queue reuse, unchanged inventories and timings including speculative builds still need verification.
