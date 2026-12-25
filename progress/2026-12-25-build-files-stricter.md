# `build.files` checks files more strictly

| Part | Now | Test |
| --- | --- | --- |
| `build.files` | Checks each file more strictly on every system. On Windows a file with a second name stops the build, as on Linux and macOS | `built_files::` in the compiler and in `tests/built_files.rs` |
| `meter/src/links.rs` | New, Windows only: one `unsafe` call, for the number of names of an open file. No built program carries it | `built_files::a_file_with_a_second_name_never_goes_in` on Windows |
| `kscript build --app` | For a script that needs `--app-data` it says that no app gets it, and what to use | `app_build::tests::each_right_that_the_app_lacks_is_told` |
| `kscript shell` | Never offers an option that it refuses | `shell::tests::only_the_options_of_the_shell_are_offered` |

Each test failed with its check taken out. A file given with `--read`, `--write` or `--edit` on Windows can still have a second name: see [the limits](../docs/security.md#changing-files).
