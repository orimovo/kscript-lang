# Test calls: fake web, scripts, output and budgets (A16)

| Added | Where |
| --- | --- |
| `client.fake`, `client.reply`, `client.sent` | `src/test_runner/calls.rs`, `kscript/client` |
| `test.run`, `test.check` | `src/test_runner/calls.rs`, `kscript/test` |
| `test.output`, `test.within` | `src/vm.rs`, `src/memory.rs`, `kscript/test` |
| `KS_TEST_FAKE`, `KS_TEST_FILE` | `src/codes.tsv` |

| Choice | Why |
| --- | --- |
| A script has the lock of its own program, not that of the tests | It may reach packages that no test imports. It has the flags of the test run and no other |
| `within` counts steps and bytes | Approved: the same on every machine |
| `kscript/test` may call what the application gives it | Else `within` and `output` were refused for any function with a right |
| The `hostTest*` calls need the very package that the application declares | A dependency could bring its own `kscript/test` and run scripts of the project |
| The same for `kscript/test-app` and `kscript/clock` | They were let through by name alone. Both have a test that failed before |

## Rules added after the second read

| Rule | Why |
| --- | --- |
| A package reaches none of `run`, `check`, `within`, `output`, `fake` and `sent`, also through a function value | They are for the application |
| A test of a library reaches the files of that library | It has no rights of the project around it |
| `test.check` reads in a process of its own | The settings of the test stay as they were |
| A script of a library's own test gets no flags of the test run. One that needs a flag stops with `KS_TEST_RIGHTS` | |
| Only the application asks the app through `kscript/test-app`, also through a function value | The answer can hold whatever the program reads |

Check: `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- test_calls::`

Not covered: the 60 s limit of `test.run` has no test. Windows and Linux are not tried: CI only.
⚠️ The library half needs this compiler: with an older one `kscript/test` and `kscript/client` do not build.
