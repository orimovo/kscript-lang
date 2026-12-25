# Questions, files and programs for scripts

Rows 05-002, 05-021, 05-065, 10-083, 10-086 and 15-195 of the [parity plan](../plans/parity/README.md).

## A question for a type of your own (05-002)

- A `fn` with a written result type raises a `Type` failure that its caller can catch: `closure_body`, `handler_return` and `plain_fields` in `src/compiler/`. No new instruction.
- `terminal.askAs` in `kscript/terminal` 0.1.0-rc.3 asks again with it. `again:` is new for `askInt`, `askNumber`, `askEmail` and `confirm`.
- `kscript/terminal` now calls a function value. Without more, every program with a function value that reads a file would fail to lock. So the caller of `askAs` answers for the function, not the library: `passed_functions` in `src/compiler/scoped.rs`.
- Tests: `tests/typed_readers.rs` here, `tests/terminal.py` in kscript-libraries.

## A file that is not there (10-086, 10-088)

Worked already with `io.readTextOrNull`, `io.exists` and `io.appendText`. New is the test of a first start and of a log that grows, in `tests/io_files.py` of kscript-libraries.
