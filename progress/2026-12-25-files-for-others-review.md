# Files that go to other people: an independent review

Parity rows 15-144 (`build.files`) and the `files` of `kscript build --app`. Reviewer: Runa.

| Read | Result |
| --- | --- |
| `build.files` (`src/built_files.rs`) | No way found to put in a settings file, a hidden file, a link or a file from outside. `cargo test --features host,fast-build --test it built_files::` on main `85ee439a`, macOS: 14 passed |
| `app.files` (`desktop/src/pack.rs` of kscript-libraries) | Copies of settings files went into the app, such as `live.env~` and `.envrc.local`. Repaired in [kscript-libraries 178](https://github.com/orimovo/kscript-libraries/pull/178), test seen failing first |

## Open in `app.files`

Seen with a test that was not kept, for `linux-x64` on macOS. Each needs a decision, as it changes what an app gets.

| What goes into the app today | `build.files` |
| --- | --- |
| `.git/config`, `.npmrc` and `.kscript/services/` from a listed folder | Leaves them out and names them |
| A file with a second name (hard link) | Stops the build |
| Neither is named in the output | Names each file that goes in |

The [desktop chapter](../docs/desktop.md#what-the-app-may-do) now warns of the first two.

Not tried: Windows, Linux, a real app of the released window program.
