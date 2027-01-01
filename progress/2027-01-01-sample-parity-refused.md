# Refused samples are checked at their place

Before the mistake files of the C# samples are converted ([the base](2027-01-01-sample-parity.md)).

| Change | Detail |
| --- | --- |
| C# record | Each refused file holds its errors: file, code, line, column, the word pointed at and the message. 207 files |
| `native` | Runs `check` on every converted file that is not a test or a running program, and compares count, line and word. The native codes are recorded in `tests/samples/refused/` |
| Found at once | Five converted files of `sudoku` and `warehouse` do not pass `check` (gap S-2) and had counted as the same |

| Faster | Samples run side by side. On a pull request the quick checks run them when sample files change, on the VM only; the full run also builds every program |
| Added files | A batch lists a file that has no original under `added` in its gaps file, with why |

Tests in `tools/test_samples.py`: a wrong line or word, a second error, an accepted mistake and another code each fail.

Checked: `python3 -B tools/check.py`, and `native` with the 0.24.1 release on Linux. Not checked: Windows and macOS.
