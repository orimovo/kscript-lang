# Release runners after a queue replacement

Milestone 0. A closed queue draft can leave its push workflow running while
the next draft waits for the same Macs. Language draft [#811](https://github.com/orimovo/kscript-lang/pull/811)
was replaced by #812. Its [push](https://github.com/orimovo/kscript-lang/actions/runs/52550751558)
was cancelled manually after verifying the exact branch and SHA.

Use the opt-in Scurry queue guard for future closures. On a squash merge,
try verified Preflight reuse only with identical trees and matching provenance.
Local builds remain the fallback. No test or release gate changes.

Retry timeouts, connection resets and transient gateway errors while downloading the pinned Nextest archive. Verify the digest before extraction.

Check with `cd tools && python3 -B -m unittest test_ci_profile test_nextest`.
Hosted timing and automatic cancellation after a real replacement still need verification.

77 focused tests passed. The project check ran 436 tests with 37 skips and checked 565 documents. The optional reference run was omitted.
