# Retry a failed small archive download within the existing time limit

Milestone 0, [test run time](../docs/ci-cd.md#test-run-time).
The [Apple Silicon developer package](https://github.com/orimovo/kscript-lang/actions/runs/52528127066/job/162514433859)
fell back to compilation when Preflight timed out after 47.9 seconds.
The [producer](https://github.com/orimovo/kscript-lang/actions/runs/52527117224/job/162510887562)
had uploaded 24,957,460 bytes. The old log does not identify the timed-out
request. All other 23 lookups hit. The first run finished in 358 seconds.

Scurry beta.16 identifies receipt and archive timeouts separately. For
downloads up to 32 MiB, it gives the first transfer up to 15 seconds and
can retry once using the remainder of the same 45-second budget. It keeps
the verified artifact ID. Untrusted origins and invalid bytes still miss.
The new update policy supersedes the single-commit rule. All 25 Scurry
references follow the latest release tag, including the direct compatibility
checkout, cleanup and release checks. The tag resolved to beta.16 at the
time of the change. Permissions and verification rules are unchanged.

Run `python3 -B tools/check.py` and compare push jobs with the original
17,336 named observations. A successful warm run by itself cannot
demonstrate recovery from an interrupted transfer.
