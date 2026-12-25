# Parity tables: done marks after windows, apps and the second train

`plans/parity` now marks what is on `main` of kscript-lang (up to #387) and kscript-libraries (up to #190).

| | Works | Partly | Missing | Dropped | High priority left |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before | 941 | 498 | 180 | 8 | 108 |
| After | 1016 | 454 | 149 | 8 | 79 |

| Rows | From |
| --- | --- |
| 67 of 74 desktop rows, 15-145 | #366, kscript-libraries #175 |
| 01-049, 06-071, 06-081, 15-040, 15-083 | #380, compiler and host only |
| 10-083 | #374, kscript-libraries #180 |
| 05-075 | kscript-libraries #161, missed before |

- Still open, text corrected: 13-014, 13-016, 13-048, 13-062, 13-066, 13-070.
- Proof is the named test or pull request. Tests were read, not run.
- ⚠️ Released KScript 0.16.0 has no window support. Users need the next compiler release. The desktop rows count `main`.
- Library releases catalog/629.1 to 684.1 carry the window program. `main` still pins catalog/622.1, which has none.
- Not marked: CORS (06-022) and the rest of the HTTP library half and live components. Their libraries (kscript-libraries #179, #184) are not merged.
- Gap: the text of open rows was not rewritten, so some name less than `main` now does.

Check: `python3 -B tools/check.py`.
