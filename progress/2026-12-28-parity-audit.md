# Parity rows audited

28 December 2026. Markdown only. The open rows of [parity](../plans/parity/README.md) went from 114 to 109 (98 partly, 11 missing). The README table was from 26 December, so it now moves much further than that. It is counted from the rows.

## Changed

| Rows | Change | Evidence |
| --- | --- | --- |
| 14-003 | Works, written differently | kscript-libraries #366; its test file ran |
| 01-070 | Works | kscript-libraries #380; a table was encoded both ways |
| 03-048 | Works, written differently | kscript-libraries #273; its tests and a sum past int ran |
| 06-099 | Works | kscript-libraries #336; HTML, CSS, JSON and SQL were highlighted |
| 11-033 | Works, written differently | #577; a key, address and model from variables reached a fake model server under `--service` |
| 02-009, 14-112, 15-065, 15-194 | Missing to partly | kscript-libraries #273, #276; #534 |
| 01-054, 01-078, 05-041, 05-072, 06-074, 08-049, 10-057, 11-021, 14-111, 14-143, 15-045, 15-062, 15-098, 15-127, 15-163 | Text only | The row, or the code and documents on `main` |

## Not in a release yet

- kscript-libraries #336 (HTML and CSS colours), #366 and #380 are merged but not in the newest catalogue tag, `catalog/1159.1`.
- #577 (11-033) is after 0.18.0. The `kscript/ai` and services READMEs of kscript-libraries still say that `keyEnv` does not work with `--service`.

## Left as they were, unsure

- 13-062: `v0.18.0` lists `build --app`, but `docs/desktop.md` says that no release has it. Whether the released parts include the window program was not checked.
- 03-074: the completion gap was not reproduced or disproved.

## Checked

Linux x64. A release build of `main` at `81380ff` with `host,ide,testing,debug,mcp`, and `kscript-services` from kscript-libraries `74522ea`.

| Run | Result |
| --- | --- |
| `kscript test` of `kscript/test` and `kscript/math` | Passed |
| `tests/report.py`, `tests/console.py` of kscript-libraries | Passed |
| Probes that confirm a gap: a local fn calling itself (01-021), `->sum()` and `+=` on a field with `plus` (02-095), `+` on graphs (04-012), a broken graph, csv or yaml block in `check` (04-007, 03-099) | Still refused or unreported |
| `python3 -B tools/check.py` | Passed, 21 tests skipped |

Most other open rows were not run. They were left because no merged change or note since 25 December closes them. Not checked: macOS, Windows, outside services.
