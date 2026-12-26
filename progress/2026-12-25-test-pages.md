# Test pages, forms, sign-in and queued jobs (parity A16)

The work is in `kscript/test-app` and `kscript/job` of kscript-libraries (branch `feat/a16-test-pages`). Here: the docs and the parity rows.

| Rows | What closes them |
| --- | --- |
| 06-123, 06-124, 07-015, 14-024 | `reply->press`, `->element`, `->follow`, `->text` |
| 08-041, 14-029 | Sign in by pressing the app's own form |
| 10-073, 14-028 | `job.fake()->collect` after a real `->dispatch`, with `--service` and `--temp-data` |

| Check | Result |
| --- | --- |
| `python3 -B tests/test_app.py KSCRIPT [SERVICE]` in kscript-libraries | Passes on macOS with main at 21e9fcab |

Found on the way: a queue or job block of another file must be called (`jobs.Mail()`). Passing `jobs.Mail` gave "Incompatible refinement base"; the message now says to call it (`tests/typed_blocks.rs`).

Not tried: Linux and Windows.
