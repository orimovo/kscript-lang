# Windows with the settings, patterns and environments of main

`feat/desktop-apps` was built before typed settings, regular expressions and lists of problems. This is what those mean in a window and in a packaged app.

| Question | Answer | Test in `tests/own_program.rs` |
| --- | --- | --- |
| Which environment does an app run in | The one of `kscript build --app --env NAME`, else none | `an_app_has_the_settings_of_its_build_and_reads_no_env_file` |
| Does it read a `.env` file | No, not at the build and not where it starts | The same |
| What does a failed handler tell | The terminal lists each refused field once, without values. The window gets the message only | `a_failed_handler_tells_its_problems_once_and_never_a_value` |
| Who pays for a pattern that was stopped | The handler that used it, not the next one | `a_handler_does_not_pay_for_the_pattern_of_another` |
| May a [command of a library](../docs/packages.md#a-command-that-works-in-the-project) open a window | No: `KS_GRANT` | `a_command_of_a_library_opens_no_window` |
| Can a hidden value reach the window program | No: `KS_HIDDEN` | `a_hidden_value_never_reaches_the_program` |

## Repaired

| Fault | Now |
| --- | --- |
| `KSCRIPT_ENV=prod` in the project's `.env`, which is new on main, still downloaded the window program | It is refused as with `--env prod`: `a_command_finds_the_program_of_its_library_release` |
| `kscript build --app` compiled the script before the environment was chosen | It is chosen first, as for every build |
| `write` and `edit` of a dependency were called unknown when `kscript.json` had another mistake. So on main too | `a_wrong_manifest_says_where_and_what_was_meant` in `tests/settings.rs` |
| `show: true` of `kscript/process` let a program write between the calls to the window | An app keeps the text and prints it itself |
| Main and this branch both had a code `KS_PROGRAM` | A missing window program is `KS_WINDOW` |

## Open

- The `show: true` case was run by hand on macOS, with `kscript/process` 0.2.1 of `feat/script-files` in a packed app. It gets a test when that version is in the catalogue.
- Breakpoints inside a button's function do not stop the debugger.
