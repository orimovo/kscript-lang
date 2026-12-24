# Tests run in CI for every push, and the queue tests every system

| Change | Why |
| --- | --- |
| [Branch tests](../.github/workflows/branch.yml) run for every push to a branch without a PR, or by hand for tests chosen by name | Nobody needs their own machine for the Rust tests |
| [CI](../.github/workflows/ci.yml) by hand on a branch covers all that main runs | It skipped `site` when the catalogue changed before the last commit, and `profile` compared a commit with itself |
| A PR that holds the tip of main runs on Linux, Windows and macOS | Mergify merges such a PR at once. 23 of 77 PRs reached main with Linux results only |
| A PR behind main stays on Linux unless the change is sensitive | The queue cannot merge it without a new run |
| `ci-ok` refuses any skipped job that it cannot explain. `required` is gone | Nothing asked for `required`, and GitHub counts a skipped required check as passed |
| Failed tests are named on the run's page | The log of the right shard was hard to find |

[CI and CD](../docs/ci-cd.md#which-run-tests-what) has the commands.

## Measured on this branch

| Run | Jobs | Runner minutes | Answer after |
| --- | ---: | ---: | ---: |
| [Branch tests](https://github.com/orimovo/kscript-lang/actions/runs/51577075861) | 7 Linux | 20.2 | 5.3 min |
| [Two test groups by name](https://github.com/orimovo/kscript-lang/actions/runs/51577174831) | 2 Linux | 1.6 | 1.7 min |
| [CI by hand, no PR](https://github.com/orimovo/kscript-lang/actions/runs/51577163618) | 27 Linux, 12 Windows, 9 macOS | 150.6 | 6.5 min |
| [Branch tests with a failing test](https://github.com/orimovo/kscript-lang/actions/runs/51578731111) | 8 Linux | 20.8 | Named after 1.5 min |
| [CI with a failing test](https://github.com/orimovo/kscript-lang/actions/runs/51578743316) | 48 | 151.7 | `ci-ok` failed |

No job waited more than 7 seconds for a runner. The failing test is removed.

## Ten branches pushed while five PRs are queued

Simulated from the job times above and Mergify's measured 53 seconds between two PRs, with 50 macOS runners.

| Case | Slowest answer for a push | PRs merge after (min) | Most macOS jobs at once | Runner minutes |
| --- | ---: | --- | ---: | ---: |
| Before, Linux only in the queue | No run | 0, 6, 12, 18, 24 | 9 | 995 |
| Now | 5.5 min | 0, 8, 15, 23, 30 | 16 | 1,558 |
| Now, all ten are PRs that hold main | 10.4 min | 0, 11, 18, 26, 33 | 50, one waits 265 s | 2,862 |
| Not built: one batch of five on a queue branch | 5.5 min | 7 for all five | 8 | 503 |

The last row needs a merged change to `.mergify.yml`.

## What is left

- Six of 85 runs on main failed since 22 December. Each had passed on the same tree before the merge, so more coverage would not have stopped them. The tests or measurements do not always give the same answer.
- A language change can break the libraries without failing `ci-ok`. #318 did: `tests/storage.py` in kscript-libraries fails with `KS_FIELD`. Try a language branch with `gh workflow run branch.yml -R orimovo/kscript-libraries -f compiler=BRANCH`.
- Four of the last 66 merged PRs were merged by hand with admin rights, outside the queue: #298, #299 and #300 before their CI run ended, and #305 behind main. No workflow can stop that.
- A PR opened within minutes of a push is tested by both runs once, about 23 Linux runner minutes. A CI run by hand is not cancelled when its PR closes.
- Review: the quick run, the full run and main ran the same 939, 127, 1,679, 9 and 345 Linux tests per step. `tools/check.py` now refuses a `.yaml` workflow and a job name it cannot read.
- Checks: `python3 -B tools/check.py` and `actionlint`. No Rust test ran outside CI.
