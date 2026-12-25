# `build.files` checks files more strictly

| Part | Now | Test |
| --- | --- | --- |
| `build.files` | Checks each file more strictly on every system. The project folder is held from the start, every listed file is reached from it, and each file is looked at again before the build goes on. On Windows the open file is asked where it is, and a file with a second name stops the build, as on Linux and macOS | `built_files::` in the compiler and in `tests/built_files.rs` |
| `meter/src/links.rs` | New, Windows only: two `unsafe` calls, for the number of names and the path of an open file. No built program carries them | `built_files::` on Windows |
| `kscript build --app` | For a script that needs `--app-data` it says that no app gets it, and what to use | `app_build::tests::each_right_that_the_app_lacks_is_told` |
| `kscript shell` | Never offers an option that it refuses | `shell::tests::only_the_options_of_the_shell_are_offered` |

Each test failed with its check taken out, the ones for Windows in a Windows run. The two new messages have no test of their own. A file given with `--read`, `--write` or `--edit` on Windows can still have a second name: see [the limits](../docs/security.md#changing-files).
