# The language samples: every check that can run does

The tests of a difference that is on purpose now expect native's answer, with what C# expected in a comment and the difference in its row. In a test with a real gap the checks that do not need it come first. The signing key, hash and fake model tests call `kscript/crypto` and `kscript/ai`.

A mistake that no `catch` takes is read from a script that a test runs: the `fatal*.kscript` files, listed as added in [a.json](../tests/samples/gaps/a.json).

## Still never run

47 checks in 32 tests stand behind a check that fails first, down from 151 in 78.

| Row | Checks | Behind |
| --- | ---: | --- |
| A-7 | 6 | `kscript/io` needs a `host` grant that the runner does not give |
| A-34 | 5 | no typed graph |
| A-28 | 4 | `err->where().calls` differs from `err.calls` |
| A-21 | 3 | a test writes no file without `--write` |
| A-22 | 3 | `kscript/client` gets no grant, so the HTTP test still stands in |
| A-27 | 3 | a built-in error has no status |
| A-29 | 2 | a built-in error type is no value |
| A-38 | 2 | no `cells` or `positionsOf` on a grid |
| A-57 | 2 | no matcher for part of a map |
| A-60 | 2 | a trailing comma on one line is accepted |
| A-158 | 1 | `KS_CURRENCY` is fatal |
| A-160 | 1 | `crypto.jwk` orders its keys otherwise |
| A-17 | 1 | a library error is another type, here fatal |
| A-20 | 1 | no column read of a csv |
| A-32 | 1 | a test cannot set the log level |
| A-33 | 1 | two combinations pass the step limit |
| A-37 | 1 | a graph written as JSON cannot be read back |
| A-40 | 1 | a mask symbol cannot be a function |
| A-41 | 1 | money is 64 bits |
| A-42 | 1 | no error listing the groups |
| A-43 | 1 | a checked text keeps no text as given |
| A-45 | 1 | `PT1H30M` is no duration |
| A-47 and A-48 | 1 | a big number as JSON, both ways |
| A-58 | 1 | progress draws a bar into a pipe |
| A-59 | 1 | a test cannot answer a question |

## The runner

`rights_of` gave `--service local` to every test of a project that has a grant, and under it `test.cli` of `run` answers `KS_USAGE`. A test now gets the service only where it, or a file that it names, imports a granted library. Test: `test_only_what_reaches_a_granted_library_gets_the_service`.

## Checked

`python3 -B tools/check.py` and `python3 -B tools/samples.py native` with catalogue `catalog/1408.1` on Linux.

Not checked: Windows and macOS.
