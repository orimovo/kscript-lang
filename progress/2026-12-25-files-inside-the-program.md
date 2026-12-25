# Files inside a built program, first step

Parity row 15-144. Security reading below: it decides which files of a project go into a program that others get.

| What | Where |
| --- | --- |
| `"build": {"files": [...]}` puts the listed files into the built program and prints them | [rules](../docs/security.md#files-inside-a-built-program), `src/built_files.rs` |
| The files stand behind the program in its slot. The runtime is unchanged | `src/backend.rs` |
| `--app` carries them too. `app.files` stays as it is | `src/app_build.rs` |
| `--native` refuses, instead of leaving them out | `src/main.rs` |
| A command without host calls refuses `build` in kscript.json | `src/modules.rs` |

**Not built.** The program cannot read the files: that is the second step, which adds to the runtime (`hostRead`, `hostReadBytes`, `hostReadLines`, `hostStat`, `hostList`, `hostCopy` and ranges, and the rule that a file of the same name on disk is not read).

| Check | Result |
| --- | --- |
| `cargo test --features host,fast-build --test it built_files::` | The 11 tests failed before the change and pass after it, on macOS |
| The same without features, and with `host` only | The one test of each passes |
| Unit tests `manifest backend:: app_build image built_files terminal`, and `fast_build:: build_session:: manifest app_ diagnostics::` | Passed after the reference got the `build` entry |
| `cargo clippy --all-targets -D warnings` with the features of CI | Passed |
| Windows, Linux, `--app` with a window program | Not tried here |

The size of the production command is for CI to measure. Its change is two names in the manifest checks.

## Security reading

| Found | Repair | Test, seen failing first |
| --- | --- | --- |
| A folder that became a link between its check and the reading of a file put a file from outside into the program | The real path of an open file must be the listed one, or the build ends | `what_takes_the_place_of_a_checked_path_does_not_go_in` |
| `prod.env2` and `prod.envrc-old` went in as copies of settings | Only a letter behind `env` or `envrc` makes another word of it | `files_of_settings_never_go_in`, `a_name_of_settings_is_known_in_every_form` |

New tests without a finding: other names of Windows, a junction (Windows only), a library with `build`, a second kscript.json in a listed folder, names with accents.

**Left as it is.** Windows does not show a second name of a file, so a hard link goes in there and is printed. `emit-rust` writes no program and says nothing about `build.files`. Someone who can swap a folder and swap it back during the build is not stopped.

**For the second step.** The program has to read the files as data that anyone can change: check every length and name again, and a slot without files, or one that the program fills to its end.
