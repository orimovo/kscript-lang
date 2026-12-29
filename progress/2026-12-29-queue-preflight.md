# Build the source PR once and keep Mac runners available

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time).
The [queue push](https://github.com/orimovo/kscript-lang/actions/runs/52534525343)
uses the source PR head 1f740f6f. Its [draft Preflight](https://github.com/orimovo/kscript-lang/actions/runs/52534534235)
built 5c333ada instead. Only the source head can satisfy Scurry's lookup. Skip the six Preflight
calls for the queue prefix. Preserve ordinary drafts and every queue check.

On [main](https://github.com/orimovo/kscript-lang/actions/runs/52534501150)
a Mac worker waited 381 seconds to start. A main merge matching the PR
archive inputs can still start workers early. Start the 13 default and
10 host workers after their respective producers on a known mismatch
or other events. The Git comparison only schedules work. It cannot
approve an archive. The three short offline partitions become one
complete offline run. The Linux verifier checks ten native host receipts
and saves the same macOS timing history using Scurry beta.17.

The new regressions failed against the old workflow. Run the following
from tools. All 65 checks passed locally. The full python3 -B tools/check.py run passed with 431 cases including 37 skips. Hosted waits, archive hits,
full CI timing and named test counts must be measured after merge.

    python3 -B -m unittest test_archives test_ci_profile test_ci_platforms test_quick_tests
