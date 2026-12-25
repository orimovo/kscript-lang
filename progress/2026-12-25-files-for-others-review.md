# Files that go to other people: file checks are stricter

Parity rows 15-144 (`build.files`) and the `files` of `kscript build --app`. Reviewer: Runa. Change: Signy.

| Way | Result |
| --- | --- |
| `build.files` (`src/built_files.rs`) | `cargo test --features host,fast-build --test it built_files::` on main `85ee439a`, macOS: 14 passed |
| `app.files` (kscript-libraries) | File checks are stricter since [kscript-libraries 178](https://github.com/orimovo/kscript-libraries/pull/178) |

The rules are in the [desktop chapter](../docs/desktop.md#what-goes-into-the-app) and [security](../docs/security.md#files-inside-a-built-program).
