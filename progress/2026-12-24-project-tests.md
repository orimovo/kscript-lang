# Tests and second programs of a project

Unreleased. Security-relevant: how a project's folder and lock are found, rights for a test run, and a host call for tests.

| What | Where |
| --- | --- |
| A failed test shows both sides, its line with a caret, the reason of a `throw` and what it printed | [rules](../docs/testing.md#when-a-test-fails) |
| `tests/` and `scripts/` import the project's files and packages | [rules](../docs/packages.md#the-folder-of-a-project) |
| One lock for all programs of a project, and one list for the tests | [rules](../docs/packages.md#one-lock-for-a-project) |
| `--read`, `--write`, `--edit`, `--read-env` and `--service` for `kscript test` | [rules](../docs/security.md#rights-for-a-test-run) |
| `--temp-data`: fresh data for each test file | [rules](../docs/testing.md#a-database-for-each-test-file) |
| A test asks the main program, without a listener | [rules](../docs/security.md#asking-the-app-of-a-test) |

⚠️ Changed for existing projects:

| Before | Now |
| --- | --- |
| A script in a folder below `kscript.json` was a project of its own | It belongs to that project, and uses its packages and lock |
| `kscript lock tool.kscript` replaced the list of `main.kscript` | It adds a list. `main.kscript` still runs |
| `kscript lock` read one program | It reads every listed program and the tests again |
| `kscript lock --env dev` recorded packages for one file | It records them for each program, and for the tests once `kscript lock --tests` has run |
| `kscript test` also ran the tests and examples of installed packages | It leaves their folders out. Name the folder to test one |
| Two programs or a tests list in a lock | Schema version 2. An older `kscript` refuses it and leaves the file alone. With one program the file is byte for byte as before |

**Order.** This change first. Then in kscript-libraries: `kscript/test` passes `expected` and `actual` to `TestFailure`, and the new package `kscript/test-app` asks the app through `hostTestRequest`. Both need nothing more from this repository.

| Left out | Why |
| --- | --- |
| `kscript/test-app` | Packages belong in kscript-libraries. Until then only the host part is there |
| Rolling data back after each case, setup and teardown | Not decided |
| The places that called a `throw`, as `calls` | Built with the arguments of a script, on another branch |

Checks: `cargo test --features host,ide,fast-build --test it -- test_ project_locks:: project_root:: packages:: lsp::`. The same with a real service program: tables made in one test file are gone in the next, and the app of the project reads what the test stored.

An independent review followed on the same day. It found and fixed eight problems, each with a test: [findings](../SCRATCHPAD.md).
