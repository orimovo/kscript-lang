# The language samples: every check that can run does

The tests of a difference that is on purpose now expect native's answer, with what C# expected in a comment and the difference in its row. In a test with a real gap the checks that do not need it come first. The signing key, hash and fake model tests call `kscript/crypto` and `kscript/ai`.

A mistake that no `catch` takes is read from a script that a test runs: the `fatal*.kscript` files, listed as added in [a.json](../tests/samples/gaps/a.json).

## Still never run

50 checks in 33 tests stand behind a check that fails first, down from 151 in 78. By row: A-7 (6), A-34 (5), A-28 (4), A-60 (4), A-21 (3), A-22 (3), A-27 (3), A-29 (2), A-38 (2), A-57 (2), A-158 (1), A-160 (1), A-17 (1), A-20 (1), A-32 (1), A-33 (1), A-37 (1), A-40 (1), A-41 (1), A-42 (1), A-43 (1), A-45 (1), A-47 and A-48 (1), A-58 (1), A-59 (1), A-61 (1).

The HTTP retry test still stands in: the runner grants `kscript/client` nothing. The file path tests stop at `KS_GRANT` for `kscript/io`.

## Checked

`python3 -B tools/check.py` and `python3 -B tools/samples.py native` with catalogue `catalog/1408.1` on Linux.

Not checked: Windows and macOS.
