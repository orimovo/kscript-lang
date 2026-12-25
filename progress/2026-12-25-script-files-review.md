# Review of questions, files and programs for scripts

Second reading of [what was built](2026-12-24-script-files.md), rows 05-002, 05-021, 05-065, 10-086, 10-088 and 15-195 of the [parity plan](../plans/parity/README.md).

## Repaired

| Fault | Now | Test |
| --- | --- | --- |
| A `fn` with a written record type could no longer return a literal with a private or hidden field, a function, the bare word of an enum, or a private default. It worked before the new check | Such a literal is built field by field again: `checked_whole` in `src/compiler/literals.rs`. A wrong field stays fatal there | `a_record_may_need_the_types_of_its_fields` in `tests/typed_readers.rs` |
| On Windows `--exec C:\tools\GIT.EXE` was refused, because the name was cut only at `.exe` in small letters | Any case, `named_by` in `src/process.rs` | `a_file_gives_its_name_without_the_ending_of_the_system`, which runs on every Unix |
| The check that every code has an entry took a made-up variable of a test for a code, and was red on every system | Another name | `every_emitted_code_has_a_complete_registry_entry` |
| Documents said that `input:` and one line of a file hold 1 MiB. The value around them counts too | "A little less than 1 MiB" | `tests/process_run.py` and `tests/io_files.py` of kscript-libraries, with 1,048,000 characters |

## Attacked without a finding

Files, loops and programs on the VM and in a built program, rights while locking.

- Files: links to a file and to a folder, a hard link, a pipe, a folder, names outside the folder, a file that is cut, removed, renamed over or exchanged for a link or a pipe in the middle of a loop, `\r\n` and a character across the end of a piece, bytes that are not UTF-8.
- Loops: an endless `part()` with and without items, one that throws, `break`, `continue`, `return` and `throw` in nested loops, a `part()` of another file, a package that loops over a struct whose `part()` needs a right it lacks.
- Programs: odd names and values of variables, a hidden value in each option, every form of a folder outside, output without an end, input that nobody reads, a program that stays, one that a program leaves behind, `show` in a service.
- Rights: `terminal.askAs` as a value, inside another function, with a named function and in a nested question.

With 64 MB granted, a file of 396 MB took 20 MB on the VM and 3 MB in a built program. Lines of 1 MB took 32 MB and 15 MB.

## Open

- `askAs("Age?", fn(typed): Age => typed->toInt())` ends the script with `KS_OVERFLOW` for a number from about 19 digits. No `catch` takes that failure yet. `feat/scripts` calls it `Math`: then `askAs` can take it too.
- A run still ends after 50,000,000 steps, so 05-021 is partly done.
