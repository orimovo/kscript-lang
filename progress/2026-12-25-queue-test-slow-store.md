# Queue and shared store tests on a slow machine

Milestone: library quality gates. Rule: a test must not fail because a store call was slow. Change: tests only, [kscript-libraries#185](https://github.com/orimovo/kscript-libraries/pull/185).

| Question | Answer |
| --- | --- |
| Failure | `a_lease_belongs_to_one_worker_until_its_deadline`, Windows, run 51773814145 |
| Cause | A 1 second lease was asked about as if still held. The queue was right |
| Proof | A test-only 1.5 s stall after call 12 of the test fails at the same line |
| Same fault found | Jobs: waiting counts, held cron tick. Shared: eviction, full tables, leases |
| Repair | Ask about a held thing with a long lease. Use a short one only to wait for its end |

## Checks

| Check | Result |
| --- | --- |
| `cargo test --locked --bin kscript-services -- jobs::tests shared::tests` | 37 passed |
| Same, one run for each stall after call 1 to 45, four heavy tests left out | Before: 6 tests fail. After: none |
| Nine deliberate breaks of the SQLite stores | All noticed |
| Checks of kscript-libraries#185 | All 33 jobs passed, with PostgreSQL and Redis on Linux and SQLite on Windows |

The stall runs were on macOS with SQLite only.

## Rule for new store tests

Never assert that a lease, hold or value of less than 2 seconds is still held.

## Gaps

Windows of 2 seconds or more remain in `values_expire_and_add_keeps_the_winner`, `windows_count_only_admitted_calls_and_reset` and `one_of_many_gets_a_lock_or_adds_a_value`.
