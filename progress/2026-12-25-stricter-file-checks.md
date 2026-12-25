# File checks are stricter

Parity rows 15-144 (`build.files`) and the `files` and `rights.service` of `kscript build --app`. With the branch of the same name in kscript-libraries.

| Check | Where |
| --- | --- |
| One table of file names for both repositories | `tests/settings_names.json` |
| The file of `rights.service` | `tests/built_files.rs`, `the_services_file_of_an_app_is_checked_as_a_listed_file` |

`cargo test --features host,fast-build --test it built_files::` and `--bin kscript built_files::`: passed on macOS. Both new checks seen failing first.

Not checked here: Windows and Linux, which [Branch tests](../docs/ci-cd.md#which-run-tests-what) run.
