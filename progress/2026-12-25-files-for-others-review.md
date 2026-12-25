# Files that go to other people: an independent review

Parity rows 15-144 (`build.files`) and the `files` of `kscript build --app`. Reviewer: Runa.

| Read | Result |
| --- | --- |
| `build.files` (`src/built_files.rs`) | No way found to put in a settings file, a hidden file, a link or a file from outside. `cargo test --features host,fast-build --test it built_files::` on main `85ee439a`, macOS: 14 passed |
| `app.files` (`desktop/src/pack.rs` of kscript-libraries) | Copies of settings files went into the app, such as `live.env~` and `.envrc.local`. Repaired in [kscript-libraries 178](https://github.com/orimovo/kscript-libraries/pull/178), test seen failing first |

## Found in `app.files`, then closed

Seen with a test that was not kept, for `linux-x64` on macOS. Closed the same day in [kscript-libraries 178](https://github.com/orimovo/kscript-libraries/pull/178), by the rule of `build.files`.

| Went into the app | Now |
| --- | --- |
| `.git/config`, `.npmrc` and `.kscript/services/` from a listed folder | Left out and named, at most ten. A listed hidden name stops the build |
| A file with a second name (hard link) | Stops the build. Windows asks the open file, as `build.files` does |

`tests/app_files.py` there asks `build.files` and `app.files` about the same files, and compares the text of the function that says which names hold settings. The [desktop chapter](../docs/desktop.md#what-goes-into-the-app) has the rules.

⚠️ Behaviour change: an app that listed a hidden name, or needed a hidden file of a listed folder, no longer gets it.

`app.files` also reaches and checks each file as `build.files` does since lang 378, and takes a name only as spelt on the disk.

Still different: `build.files` holds 16 MB, 4,096 files and folders and 32 deep, and prints each file that goes in.
