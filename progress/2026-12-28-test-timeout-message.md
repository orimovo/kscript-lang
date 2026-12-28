# A test that reaches test.timeout always says so

The runner measured the test from a clock read after the deadline was set, so a test ended by its deadline could measure just under it and lose the `test.timeout` message. Seen once on Windows in release run 52341119353. The clock is now read first. The test is unchanged.

Checks: see the PR. Not reproduced on Linux; Windows not run.
