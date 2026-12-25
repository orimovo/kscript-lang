# `kscript describe` reads a library that only tests may use

| | |
| --- | --- |
| Fault | `kscript describe kscript/test-app`, its docs page and `kscript://docs/lib/test-app` answered `KS_TEST_ONLY` |
| Cause | To describe a library, the compiler puts it below an empty program. Only a test may ask the app of a project |
| Now | The empty program is an empty test. It never runs, and the check for real programs is the same |
| Found by | `mcp::server::every_listed_resource_can_be_read` with the catalogue of the commands branch of kscript-libraries |

Check: `cargo test --features host,docs,testing --test it docs`. The test is `describe_reads_a_library_that_only_tests_may_use`.
