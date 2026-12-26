# Choosing, repeating and reporting tests

Robin approved the spellings on 25 December.

| Added | How | Rows |
| --- | --- | --- |
| Setup | `fn beforeEach()`; a test with one parameter gets its value | 14-008 |
| Tables | `@cases(rows)`, one test for each row | 14-010 |
| Skip and only | `test.skip("why")`, `@only` (refused with `--env ci` or `--locked`) | 14-011, 14-012 |
| Sentences | `///` above a test, shown and found by `--filter` | 14-007 |
| Choices | Several paths, part of a name, `--failed`, `--changed` | 14-032, 14-033, 15-112 |
| Repeat and speed | `--watch`, `--parallel` | 14-034, 14-035 |
| Build servers | `--junit FILE` | 14-036, 15-114 |

⚠️ Behaviour changes

| Change | Detail |
| --- | --- |
| `--filter` | A text that is no test's whole name now runs every test that has it |
| New files | A run in a project remembers failed names and digests under `~/.kscript/test-runs` |

Rules added after review:

| Choice | Rule |
| --- | --- |
| `--junit` | A new file or an earlier JUnit report, through no link below your project or a tested one; written as a new file and renamed |
| `--watch` | Watches the project, or folder, of every path |
| `--parallel`, `--watch` | Started processes end with the run that started them |
| `--filter` | An empty table fails only a run that takes it |
| `--changed` | A file with a failure runs again |

For a reader: `--watch` and `--parallel` start `kscript` again, and `--junit` and the remembered runs write files. Only the flags of the person who starts the tests decide this.

Check: `cargo test --features host,debug,ide,mcp,fast-build --test it test_runner::` on macOS. Not tried here: Linux, Windows.

Not built: a cleanup hook (14-009: a failed assert skips `finally`), a test block in `kscript.json` (14-037, 15-113).
