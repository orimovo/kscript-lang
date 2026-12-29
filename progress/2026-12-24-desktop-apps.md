# Windows, menus and apps to open with a double click

Unreleased, `host` builds. Security-relevant: a package starts a program of its own, handlers keep the rights of the application, and an app brings rights from its maker.

| What | Where | Rows |
| --- | --- | --- |
| A window that waits uses no steps and has no time limit | [rules](../docs/processes.md#a-librarys-own-program) | 13-003 |
| `kscript counter.kscript` finds and checks the window program | [guide](../docs/desktop.md) | 13-002, once a library release has the program |
| Handlers save files and run programs. A database or an HTTP client beside the window | the same | 13-004, 13-005 |
| Close, a title that follows the state, second windows, questions, errors in the window | `kscript/desktop` 0.3.0-rc.1 | 13-007, 13-009, 13-010, 13-068 |
| Menus with keys: the bar of macOS, that of a window on Windows, and one inside the window on Linux | [guide](../docs/desktop.md#menus) | 13-056 |
| `kscript build --app` makes `Notes.app`, or a folder with `Notes.exe` or the Linux program | [guide](../docs/desktop.md#make-an-app-to-open-with-a-double-click) | 13-058 to 13-063, 13-015, 13-016, 13-022 |
| `kscript make app my-notes --desktop`, `make window`, `make component --for window` | [scaffolding](../docs/scaffolding.md) | 13-064, 13-074 |
| A counter, a recipe card and Life Lab | `examples/desktop` in kscript-libraries | 13-067 |
| The window program for six systems in the library release, its digest in the signed catalogue, and `kscript-runtime-*` in the release of KScript | `libraries.yml`, [release.yml](../.github/workflows/release.yml) | 13-002, 13-062, once released |
| Layout, text, long lists, number fields, clickable cards, tips, colours, icon | the same | 13-025 and others |

| New in the host | What it does |
| --- | --- |
| `hostOwn`, `hostOwnWait` | Ask the program of the package. The second one waits without a limit and gives the steps back |
| `hostGuard` | Calls a function and gives its value or its failure |
| `--service desktop=PATH` | Names the window program for this run |
| `"handlers": true` | A package may call functions of the application with their rights |
| `KS_PROGRAM` | There is no window program for this system |
| `kscript build --app` | Fills the runtime, and lets the window program write the app. The settings under `app` are its business |
| `--service desktop=-` | Only in the runtime of a packaged app: the window program started this one |
| `KS_APP` | The app was not built, with the setting that is wrong |

⚠️ Changed for existing programs:

| Before | Now |
| --- | --- |
| `kscript/desktop` needs `kscript/service` and `"service": true` | Neither |
| `desktop.alert` and `desktop.confirm` show Linux dialogs through `kscript-services` and return an `Answer` | They open windows on every system. `confirm` returns a bool |
| A handler that throws closes the window | The window shows it and stays |
| `ui.timer(1000, …)` | `ui.timer(1s, …)` |
| `kscript make window` writes an enum and an update function | It writes a window |
| `red`, `green` and other names had their own shades | Those of the web |

**Order.** `feat/typed-forms`, on which this stands, then this change, then `feat/desktop-apps` in kscript-libraries, then a release that has the window program in the catalogue under `programs`, and the catalogue raise. Then the first example of `docs/desktop.md` can lose `fragment`, and the dialog in `site/_components` can become a window.

| Not done | Why |
| --- | --- |
| Rights for functions of `kscript/queue`, `kscript/job` and `kscript/schedule` beside a window | The build asks for `"service": true` on `kscript/desktop`. See DESKTOP-1 in the [scratch pad](../SCRATCHPAD.md) |
| `taskbar: false` on macOS and Linux | The toolkit has it for Windows only |
| Text from right to left | The toolkit cannot |
| The download of the window program and of the runtimes, tried against a real release | No release has them yet. The rehearsal puts the file where the download would |
| An app signed by its maker, installers, updates | They need an account with Apple or a certificate |
| Dialogs to choose a file, an icon beside the clock, notifications, pictures | Not in the old KScript's rows |

**Independent review, 25 December.** Attacked with programs, and fixed with a test each:

| Found | Now |
| --- | --- |
| macOS refused the signature of an app with an accent in its name | The program inside such an app is called `app` |
| A disabled `documents` folder on Linux is the home folder, and `"edit": "documents"` gave all of it | It counts as missing |
| An app could `write` into its own folder | It does not open from there, as with `edit` |
| A script went on after its window program was gone | Its next host call ends it, and closing a busy window stops it |
| `hostGuard` in a service gave new steps without an end | `KS_GRANT` |
| A window with lists grew for as long as it was open | It forgets lists that are no longer drawn |
| A list inside a row with a key showed no rows when scrolled | It does |
| A cut download was reported as a folder that cannot be written | `KS_CATALOG` |
| Odd names, `files` that hold the output folder, line ends in a launcher | Refused at the build |

Sizes on macOS arm64, release. Before is `ce99e992`, `feat/typed-forms`, on which this branch stands.

| Size | Before | After |
| --- | ---: | ---: |
| Production command | 2,411,216 | 2,411,216 |
| Built program without host calls, by size of template | 369,828 to 1,072,628 | the same |
| Built program with host calls, template | 1,404,308 | 1,404,388 |
| Program inside a packaged app, template | | 1,428,212 |
| Developer command | 10,109,392 | 11,629,120 |
| Window program | 4,476,448 without menus and packaging | 5,047,680 |

Checks, in this repository:

```sh
cargo test --features host,fast-build --test it -- own_program make::
python3 -B tools/check.py
```

In kscript-libraries: `window.py`, `window_program.py`, `app_program.py --shell`, `desktop_samples.py`, `programs.py` and `cargo test --manifest-path desktop/Cargo.toml`. Its branch run opens real windows and a packaged app on Linux x64, macOS arm64 and Windows x64, and run 51707927280 passed on all three. The Windows machine has no graphics card, so Mesa draws there. `kscript build --app` printed the path of an app in the long form of Windows, which PowerShell refuses. It prints the usual form now.
