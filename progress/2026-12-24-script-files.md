# Questions, files and programs for scripts

Rows 05-002, 05-021, 05-065, 10-083, 10-086 and 15-195 of the [parity plan](../plans/parity/README.md).

## A question for a type of your own (05-002)

- A `fn` with a written result type raises a `Type` failure that its caller can catch: `closure_body`, `handler_return` and `plain_fields` in `src/compiler/`. No new instruction.
- `terminal.askAs` in `kscript/terminal` 0.1.0-rc.3 asks again with it. `again:` is new for `askInt`, `askNumber`, `askEmail` and `confirm`.
- `kscript/terminal` now calls a function value. Without more, every program with a function value that reads a file would fail to lock. So the caller of `askAs` answers for the function, not the library: `passed_functions` in `src/compiler/scoped.rs`.
- Tests: `tests/typed_readers.rs` here, `tests/terminal.py` in kscript-libraries.

## A loop over the lines of a long file (05-021)

- `for` takes a struct whose `part()` gives a part with `items` and `rest`: `each_part` in `src/compiler/iteration.rs`. The compiler writes a loop around the loop over a list, so there is no new instruction and `break`, `continue`, `return` and `try` work as before.
- `hostReadLines` in `src/lines.rs`, under `--read`. `io.lines(name)` in `kscript/io` 0.4.0.
- Beyond the plan: the call also compares the 64 bytes before the next line, so a log that is emptied and filled again in place is noticed too. On Windows this also covers a time of making that the disk gives to a new file.
- Open: a run still ends after 50,000,000 steps, so the longest files need the change of `feat/scripts`.
- A new version of `kscript/io` also needs its digests in `libraries/_starter/kscript.lock` of kscript-libraries, or `make app --web` ends with `KS_LOCK_DRIFT`.
- Tests: `tests/part_loops.rs`, `src/lines/tests.rs`, `tests/io_files.py` in kscript-libraries.

## Several programs, with a folder, variables and input (05-065, 15-195)

- `--exec NAME=/absolute/file`, up to eight times. A flag without a name takes the file name, so one program works as before.
- `hostProcess` has a third operand: `program`, `folder`, `env`, `keep`, `input` and `show`. The compiler fills in `null` for older adapters. A package cannot give it, because `keep` hands on variables of the application.
- `process.run` of `kscript/process` 0.2.0 has these as parameters.
- `show`: the host lends its own streams (`lend` in `src/runtime.rs`). Where it cannot, it gives the texts and the library prints them.
- Changed for every program that gets input, `kscript deploy` too: a program that stops reading early is no `KS_IO` any more. Its exit code decides.
- Tests: `src/process/tests.rs`, `tests/process_timeout.rs`, `tests/process_run.py` in kscript-libraries.

## Folders of the application (10-083)

- `io.app(kind)` in `kscript/io` 0.5.0 and the flag `--app-data`: the folders that the system keeps for one application. `src/app_folders.rs` finds, makes and claims them.
- One host call, `hostApp`. It gives the folder to the same operations as `--read` and `--edit` have, as an argument. The granted folders are not touched, so nothing has to be put back after an error.
- The compiler writes the name in: `app_name` in `src/modules.rs`. A right that no manifest can give keeps packages out: `RIGHTS` in `src/compiler/scoped.rs`.
- `kscript test --app-data` has a private folder for each test file: `src/test_data.rs`.
- `app-data` is an option of KScript now, so no parameter of `main` can have the name `appData`.
- Tests: `src/app_folders/tests.rs`, `tests/app_folders.py` in kscript-libraries.

## A file that is not there (10-086, 10-088)

Worked already with `io.readTextOrNull`, `io.exists` and `io.appendText`. New is the test of a first start and of a log that grows, in `tests/io_files.py` of kscript-libraries.
