# Parity tables refreshed

`plans/parity` now counts what is on `main` of kscript-lang (up to #366) and kscript-libraries (up to #173).

| | Works | Partly | Missing | Dropped | High priority left |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before | 817 | 598 | 204 | 8 | 155 |
| After | 941 | 498 | 180 | 8 | 108 |

- Each changed row names a test on `main`, or says which program was run.
- Gap: rows that were not changed were not all re-run.
- Gap: `tools/parity.py` does not count these tables.
