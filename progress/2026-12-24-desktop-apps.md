# Windows for as long as a person wants

Unreleased, `host` builds. Security-relevant: a package starts a program of its own, and handlers keep the rights of the application. First half of the desktop work. Menus, packages for each system and the release workflow follow.

| What | Where | Rows |
| --- | --- | --- |
| A window that waits uses no steps and has no time limit | [rules](../docs/security.md#a-librarys-own-program) | 13-003 |
| `kscript counter.kscript` finds and checks the window program | [guide](../docs/desktop.md) | 13-002, once a library release has the program |
| Handlers save files and run programs. A database or an HTTP client beside the window | the same | 13-004, 13-005 |
| Close, a title that follows the state, second windows, questions, errors in the window | `kscript/desktop` 0.3.0-rc.1 | 13-007, 13-009, 13-010, 13-068 |
| Layout, text, long lists, number fields, clickable cards, tips, colours, icon | the same | 13-025 and others |

| New in the host | What it does |
| --- | --- |
| `hostOwn`, `hostOwnWait` | Ask the program of the package. The second one waits without a limit and gives the steps back |
| `hostGuard` | Calls a function and gives its value or its failure |
| `--service desktop=PATH` | Names the window program for this run |
| `"handlers": true` | A package may call functions of the application with their rights |
| `KS_PROGRAM` | There is no window program for this system |

⚠️ Changed for existing programs:

| Before | Now |
| --- | --- |
| `kscript/desktop` needs `kscript/service` and `"service": true` | Neither |
| `desktop.alert` and `desktop.confirm` show Linux dialogs through `kscript-services` and return an `Answer` | They open windows on every system. `confirm` returns a bool |
| A handler that throws closes the window | The window shows it and stays |
| `ui.timer(1000, …)` | `ui.timer(1s, …)` |
| `red`, `green` and other names had their own shades | Those of the web |

**Order.** This change first, then `feat/desktop-apps` in kscript-libraries, then a release that has the window program in the catalogue under `programs`, and the catalogue raise. Then the first example of `docs/desktop.md` can lose `fragment`, and the dialog in `site/_components` can become a window.

| Not done | Why |
| --- | --- |
| Rights for functions of `kscript/queue`, `kscript/job` and `kscript/schedule` beside a window | The build asks for `"service": true` on `kscript/desktop`. See DESKTOP-1 in the [scratch pad](../SCRATCHPAD.md) |
| `taskbar: false` on macOS and Linux | The toolkit has it for Windows only |
| Text from right to left | The toolkit cannot |
| The download of the window program, tried against a real release | No release has one yet |

| Size, macOS, release | Before | After |
| --- | ---: | ---: |
| Production command | 2,411,216 | 2,411,216 |
| Built program without host calls, all three sizes | 373,920, 430,400 and 1,205,728 | the same |
| Built program with host calls | 1,666,448 | 1,666,528 |
| Built program with a window | | 2,476,112 |
| Window program, with clipboard, fonts of the system and colour emoji | 3,745,888 | 4,476,448 |

Checks: `cargo test --features host,fast-build --test it -- own_program`, and in kscript-libraries `window.py`, `window_program.py` with real windows and `cargo test --manifest-path desktop/Cargo.toml`.
