# Files inside a built program, first step

Parity row 15-144. Security reading owed: it decides which files of a project go into a program that others get.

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
