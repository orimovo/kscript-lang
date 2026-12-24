# Two reasons why a newer library catalogue could not be raised

The [compatibility run](https://github.com/orimovo/kscript-lang/actions/runs/51645715714) of `catalog/542.1` failed twice:

| Failure | Cause | Fix |
| --- | --- | --- |
| `fenced_conversion_on_pinned_libraries` | It compared the exact error sentence of `kscript/json`, which has changed | It checks that a sentence is there, and that the built program prints the same one |
| One Windows job | The connection was lost while [the catalogue](../tools/catalogue.py) was downloaded | Two more tries after a lost connection or a server fault. A 404, a wrong digest and a redirect off HTTPS still fail at once |

Check: `python3 -B tools/test_catalogue.py` and the compatibility run on this branch.
