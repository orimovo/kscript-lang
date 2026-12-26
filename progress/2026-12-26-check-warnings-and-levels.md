# Unused code warnings and their levels

Rows 01-115, 14-100, 14-103 and 15-107 work. 01-116 lacks rules of your own.

| Change | Where |
| --- | --- |
| `KS_UNUSED`, `KS_DEAD_CODE`, `KS_DROPPED`, `KS_NOT_CALLED`, `KS_ELSE_RETURN` | `src/lint/unused.rs` |
| `// kscript: allow`, `check` in kscript.json, `--print-config`, a standard from a dependency | `src/lint.rs` |
| `check --fix` removes unused imports | `src/fixes.rs`, `src/mend.rs` |
| The editor shows what `check` warns about and fades unused code | `src/lsp/checks.rs` |
| A name that starts with `_` is quiet, also for `KS_NAMING` | `src/naming.rs` |

Checks: `tests/lint.rs`, `lsp::unused_code_is_faded_and_an_unused_import_has_a_fix`.

- A dropped `==` or `!=` between plain values stays the compile error `KS_NO_EFFECT`. `KS_DROPPED` covers the other comparisons.
- Uses are counted from the words of the source, so a name written in text or in a fence counts as used. A file of more than 150,000 tokens gets no unused warnings.
- An import is used when its file, or one it imports, declares a block: `check --fix` removed the import that brought the jobs to the worker. Tests: `worker::an_import_that_only_brings_jobs_is_not_unused`, `lint::an_import_of_a_file_with_blocks_is_not_unused`.
- `check` of the application is left out of its lock. A package's stays in.
- The documentation example check now lets an example leave a name unused.
- Not run: the libraries' own tests with this compiler.
