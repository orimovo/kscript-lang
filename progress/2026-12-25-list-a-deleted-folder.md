# A listing and a folder that goes

`disk::tests::two_calls_at_once_end_like_one_after_the_other` failed on Windows in [this run](https://github.com/orimovo/kscript-lang/actions/runs/51779952769): a deep listing gave `KS_IO` while the empty folder `name` in it was deleted.

`KS_IO` was wrong. Windows refuses a folder that is being deleted as it refuses one that may not be read. The listing took the first answer. A look at a name already tries again then; reading a folder did not.

| Reading a folder that | Before | Now |
| --- | --- | --- |
| Is being deleted, on Windows | `KS_IO` | Looks again, then missing: listed without contents, or `KS_FILE_MISSING` for the listed folder itself |
| Is held for a moment | `KS_IO` | Listed |
| Stays refused (access denied, held for good) | `KS_IO` at once | `KS_IO` after a second |
| Is on a broken disk | `KS_IO` | `KS_IO`, after three more tries |

`delete(name, all)` reads folders the same way, so it has the same fix.

A security review found what looking again opens on Windows, which follows junctions: one that takes the folder's place during the wait would be read. Each new try now looks at the folders above and then at the folder. A link above ends the call with `KS_IO`, so that nothing after it is read through the link. A failure part way through the names counts as missing only when the system says not found, so a failing disk stays `KS_IO`.

Four tests in [tests.rs](../src/disk/tests.rs), Windows only: deleted while listed, busy for a moment, refused for good, and a junction that comes during the wait. No other system can refuse a folder this way, so they cannot run on macOS or Linux. Before the fix, the first two [failed on Windows](https://github.com/orimovo/kscript-lang/actions/runs/51782935512) with `KS_IO`. The test of two calls stays as strict as it was.
