# Two more C# programs on native, and tighter sample checks

Follows [the base](2027-01-01-sample-parity.md).

| Change | Detail |
| --- | --- |
| Converted | The `pathfinder` and `calculator` programs and their tests |
| Token types | C# chose a token's kind by a factory and read its neighbour. Native has one checked text type, functions on it, and the token before passed in |
| A gap can name what native prints instead | So the rest of that program is still compared exactly (S-3) |
| Step budgets | A budget more than 2.5 times what its test takes fails. One was set again to about twice |
| `construct` | The computed field is `private set` with no default, so another file cannot skip the factory |
| A gapped test | Names `past`, `instead` or how it `fails`; anything else fails the run |
| Added files | Each has to be there, say why and pass `check` |
| Refused and failing files | `check` exiting with no error named fails; places compare the whole path; a program that checks and then fails is run |

Found: S-3, a list that fails its item type says only `Invalid value type`. The C# program prints which item failed and why.

Checked: `python3 -B tools/check.py` and `python3 -B tools/samples.py native` with the 0.24.1 release, on Linux. Not checked: Windows and macOS.
