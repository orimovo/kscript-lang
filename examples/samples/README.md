# The C# samples, in native KScript

Each file here is the file of the same path in `samples/` of [orimovo/kscript](https://github.com/orimovo/kscript), written for native KScript with the same behaviour and the same checks. [The table of them all](#the-table-of-them-all) says which are converted and where they differ.

A test file needs `kscript/test`. Some programs need other libraries, which their imports name:

```sh
kscript lib add kscript/test
kscript test programs/tests/planner.test.kscript
```

A sample is not rewritten to hide a difference. Where native still differs, the sample stays as it should work and the files in [tests/samples/gaps](../../tests/samples/gaps/batch-1.json) name it.

## Files that are wrong on purpose

`native` runs `kscript check` on every converted file that is not a test or a running program.

| The original | The converted file has to |
| --- | --- |
| Passes C# `check` | Pass native `check` |
| Is refused by C# | Be refused with as many errors, on the same lines, at the same words |

Native's codes differ, so each batch records them once in `tests/samples/refused/<batch>.json`, and a reader reviews them. Convert the file, run `python3 -B tools/samples.py native --kscript KSCRIPT`, and copy what it says native reports:

```json
{"samples/scripts/tests/mistakes/x.kscript": [{"file": "samples/scripts/tests/mistakes/x.kscript", "code": "KS_TYPE", "line": 4, "column": 18}]}
```

Keep the lines of the original, so that the places can be compared. A place or a count that differs needs a gap or a decision that lists the file, and what is recorded still has to hold.

## A test that a gap stops

A test case listed in a gap (`file::test name`) has to fail, and the gap has to say what still may differ. Anything else fails the run.

| The gap has | The test, past the gap |
| --- | --- |
| `past` | Passes |
| `instead`: `[["what C# printed", "what native prints"]]` | Passes with that text changed in it |
| `fails`: `{"file::test name": {"code": "KS_..", "value": ".."}}` | Fails with this code and value, and no other way |

A decision (`on purpose`) that the test cannot be written around takes `fails` in the same way.

For `fails`, write any value first: the run prints what it saw. The value is what the assertion or the error saw, or its message. A test of `@cases` with one `///` sentence takes `{}` for the row in its name.

## A file with no original

A conversion can need a file that C# never had, such as the entry of a site that was served from a page file. List it beside `differences` in the batch's gaps file: `"added": [{"file": "samples/.../main.kscript", "why": "..."}]`. It has to be there, say why and pass `kscript check`.

## The table of them all

Run `python3 -B tools/samples.py inventory` to print which originals are converted and where they differ. It is not kept in git, so that two changes to the samples do not meet in one file. CI puts it into the summary of each pull request's checks.
