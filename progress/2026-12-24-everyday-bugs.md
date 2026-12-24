# Everyday bugs found by the parity audit

| Bug | Now | Test |
| --- | --- | --- |
| `view`, `orm`, `policy`, `queue` and `job` names gave `KS_NAMING` | No warning for the capital they need. A name such as `Book_shelf` still warns, on the name itself | `policy_block::a_declaration_that_needs_a_capital_is_not_a_naming_finding` |
| `kscript fmt` dropped blank lines and the final newline | Keeps one blank line where there were several, and the end of the file as it was | `formatter::line_breaks_blank_lines_and_the_last_line_stay_as_written` |
| `kscript fmt` joined lines | Keeps the author's line breaks. A `type` union, the body of `=>` and an opening `{` still stay on one line | `formatting_keeps_the_line_breaks_and_blank_lines_of_the_author`, `formatting_never_changes_a_program` |
| A second file beside `main.kscript` gave `KS_LOCK_DRIFT`, and the suggested fix broke main | It uses main's lock and never writes it ([rules](../docs/packages.md#a-second-program-beside-the-main-one)). Help names `kscript lock` without a file | `packages::a_second_program_*`, `package_authority::a_second_program_never_gains_authority_from_the_lock_of_the_first` |
| `kscript test` failed on root tests with `kscript.dev.lock` | Same cause, same fix | `packages::a_test_file_beside_the_main_program_runs_with_its_dev_lock` |
| A nested `fn` or function value that is one html fence printed `{name}` or raw values | A view like a top-level one: slots are filled and escaped | `less_ceremony::a_nested_function_returning_an_html_fence_is_a_view` |
| A failed `kscript lib add` left a package folder | Removes only what it made. `missing` lists the packages to add first | `commands::a_failed_add_leaves_no_package_and_names_the_missing_one` |

## Found by the independent review

| Bug | Now | Test |
| --- | --- | --- |
| A project that lost two library folders could not get them back: each `lib add` failed on the other one and removed its own copy | A copy that `kscript.json` lists stays | `commands::lost_library_folders_come_back_one_add_at_a_time` |
| Help for `kscript.dev.lock` named `kscript lock`, which writes the other lock | It names `kscript lock --env dev` | `packages::the_advice_for_a_lock_rewrites_that_lock` |
| The editor found no slots in a nested html function | References, definition and completion reach them | `lsp::protocol::slots_of_nested_views_share_the_symbol_model` |

## Behaviour changes

| Area | Change |
| --- | --- |
| `kscript fmt --json` | `formatted` ends with the file's newline, so pipe it through `jq -ej`, not `jq -er` |
| Nested html functions | They return `view.Html`, not text, when the file imports a typed `view` |
| `--locked` | Unchanged. A second program is refused |

## Limits

- A second program, tests included, cannot use a package that the lock does not list (`fix: package-unlisted`). Import it in the main program.
- `kscript lock OTHER` still makes OTHER the lock's program.
- A test that uses a `devDependencies` package is refused in a project with a dev lock. It was before too.
- Ctrl+C during `lib add` can leave a hidden `libraries/.add-PID` folder. Later adds still work.
- What the independent security review ran and what it only read: [scratch pad](../SCRATCHPAD.md#locks-1--second-program-and-failed-add--reviewed-other-platforms-owed).

## Checks

| Check | Result |
| --- | --- |
| Formatter over `examples/`, `site/` and the libraries, on a copy | 178 of 196 files formatted. The 18 refused are old C# syntax samples. A second pass changed none |
| Same words and same parsed program, with random breaks and comments added | 7,120 variants of those 178 files |
| Production build, `x86_64-unknown-linux-musl` | 2,974,648 bytes, from 2,984,856 on `main` |

```sh
python3 -B tools/check.py
cargo test --locked --features host,ide,fast-build --bin kscript -- formatting_
cargo test --locked --features host,ide,fast-build --test it -- packages:: package_authority:: less_ceremony:: policy_block:: formatter:: commands:: lsp::
```

Run on macOS only.
