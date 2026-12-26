# A script is excused only when it fails with the same output

Found in the security read of the join of #421 and #433.

| Before | Now |
| --- | --- |
| A library script that failed with the change was excused when the run without it failed with the same first code and exit status. A network, Docker or apt fault in that second run could excuse a real fault | The last lines that the failed attempt printed must be the same too (`tools/ecosystem.py`, `said`). Paths, temporary folders, addresses, long numbers and fractions are masked. A script that printed nothing is never excused |

⚠️ A script whose output differs for another reason, such as a random name outside a temporary folder, now stops the change.

| Left | Why |
| --- | --- |
| 7 database checks are never excused | Their names hold a random PostgreSQL path, so the two runs name them differently |
| Test cases | Still compared by file, name and code |

Checks: `python3 -B tools/test_ecosystem.py`. The two new tests of the reason failed before the change. No run on GitHub has used the second run yet.
