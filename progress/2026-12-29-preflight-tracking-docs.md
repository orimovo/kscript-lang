# Reuse PR binaries across edits to the three tracking documents

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time).
Between the head of [#804](https://github.com/orimovo/kscript-lang/pull/804)
and d79d2891, [#805](https://github.com/orimovo/kscript-lang/pull/805)
changed only PROGRESS.md, SCRATCHPAD.md and SUGGESTIONS.md. A local
replay of Scurry's main candidate and fingerprint checks rejected both
the profile and test archive. With the three names added to the producer
and consumer policies both matched. This changes future Preflights only.

The notes are checked on the current checkout. A regression requires
regular tracked files and checks for direct references in Rust and Cargo
inputs. Review computed build paths separately. Keep the README, guides
and all compiled tests in the archive key. The Linux ARM developer seed
keeps paths with other names or modes in its digest.

Three focused tests failed before the change. From tools, run
`python3 -B -m unittest test_archives test_ci_profile test_ci_platforms test_quick_tests`.
All 66 passed. Hosted time and cache hit rates remain to be measured.

The [cold host check](https://github.com/orimovo/kscript-lang/actions/runs/52548529399/job/162587854300)
failed before measurement when Cargo tried to stage target/meterZf4zyG
without its parent. Create target before either parallel process can
start. Run `python3 -B -m unittest test_performance` from tools.
All six host and musl subcases failed the new fresh-directory assertion
before the fix. The two builds still overlap, failures still stop the
measurement, and no budget changed.
