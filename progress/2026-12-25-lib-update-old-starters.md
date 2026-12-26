# `lib update` and the starters of an earlier release

| Fault (starter of 0.16.0 on 0.17.0) | Now |
| --- | --- |
| `lib update` kept every copy that `make app` had made (`elsewhere`) | A copy without a pin moves while it holds exactly the bytes of a release |
| It said `"compiles": true` for a project with 7 `KS_CALL` | The main program is compiled also when nothing moves |
| `lib add` named `lib update`, which did nothing | The named command works |

## Rows of bunch A21

| Row | Now | Test |
| --- | --- | --- |
| 15-132 | `kscript update` names `lib update` after a newer release | `update::an_update_to_a_newer_release_names_the_command_that_moves_the_libraries` |
| 15-133 | `lib update` puts back a missing `libraries/` | `library_updates::a_fresh_copy_gets_its_libraries_back_with_one_command` |
| 15-136 | `lib add ./DIR` takes a library without a command, by path, with no right | `library_updates::a_folder_of_your_own_is_added_by_its_path` |

## Rules

| Rule | Detail |
| --- | --- |
| Which bytes count | This catalogue's release, `src/released_packages.txt` (catalog/440.1, 473.1, 755.1; closed), or `released.txt` of the catalogue |
| Which folders | `kscript/` ids at `libraries/kscript-x` or `kscript-x` (web starter). Never one from GitHub |
| A changed or extra file, pinned copy | The folder stays, `reason: changed`. With a newer release the whole update stops and names it (the rule of [kept project folders](2026-12-25-kept-project-folders.md)) |
| The same, copy without a pin | Its version is not known: the whole update stops and names it, also when nothing newer goes there |
| For the next change list | On Windows, a checkout that turns line ends into CRLF makes every copy without a pin count as changed, so `lib update` stops |
| After the move | The copy has a pin, as one from `lib add` |

## Checks

| Command | Result |
| --- | --- |
| `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- library_ package projects:: catalogue:: shell:: make` | 319 passed (macOS arm64) |
| `tools/starter_upgrade.py` with the 0.16.0 binary | web, fullstack, api, app update and pass their tests |
| The same against the build of 251cc215 | web, fullstack, api and issues fail |

## Gaps

| Gap | Detail |
| --- | --- |
| The step when a new release comes out | It moves to that release by itself. A starter is checked and tested with its own release first; afterwards what passed must pass, and a failing test may only fail the same way |
| `api` and `fullstack` tests in CI | Need `kscript-services`, which the job has not. Only held to fail as before |
| Hand changes | Named in the coming change list: `Starters to change by hand: web, api.` under `changes since X.Y.Z` |
| The issues starter of 0.16.0 | Its own code no longer compiles with the new libraries. `lib update` says so and needs `--anyway` |
| Releases after 0.17.0 | Their starters need `released.txt` in the catalogue (kscript-libraries) |
| Linux x64 download path of the tool | Runs in CI only, not run here |
