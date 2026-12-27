# Clusters for the open parity rows

Branch `docs/parity-clusters`. [The plan](../plans/parity/clusters.md) puts the 255 open parity rows of `main` at `5f97ea36` into nine clusters with an order. No code and no parity row changed.

- Checked: each open row ID is in exactly one cluster (a script compared the area files with the lists).
- Gaps: most rows were grouped from their text. The plan says which findings were read in code. No KScript program was run.
- Check: `python3 -B tools/check.py`.
