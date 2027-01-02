# The samples counted in three columns

`python3 -B tools/samples.py inventory` now counts a file as **same** (no row), **same result, native spelling or on purpose** (only rows that are on purpose, each citing its decision) or **gap** (a row that is a gap, or that the file is written around). Before this a file written around a gap counted as the same.

| Files | Count |
| --- | ---: |
| Sample files | 579 |
| Same | 178 |
| Same result, native spelling or on purpose | 124 |
| Gap | 185 |
| Not yet converted | 92 |

The design owner's other findings: C-42, C-43 and C-44 are on purpose, A-157 is not (it is being fixed), A-44 says that the security reviewer may overrule it, and A-13 is answered. The [moving page](../docs/moving-from-csharp.md) says that a database of `--service local` stays between runs.

Owners that changed since [the first count](2027-01-02-samples-one-to-one.md): #1009 does A-10, A-31, A-69, A-70 and part of A-16; A-47 and the rest of A-16 are still Tamsin's; A-156 has no owner; A-12 is Priya's.

A difference that is on purpose but gives another answer with no error is marked `silent` in the gap files, and `inventory` fails unless the moving page has a line for it (the design owner's bar). Checks run: `python3 -B tools/samples.py inventory --check` and `python3 -B tools/check.py`. No compiler change.
