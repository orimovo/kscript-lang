# `lib update` and the starters of an earlier release

| Fault (starter of 0.16.0 on 0.17.0) | Now |
| --- | --- |
| `lib update` kept every copy that `make app` had made (`elsewhere`) | A copy without a pin moves while it holds exactly the bytes of a release |
| It said `"compiles": true` for a project with 7 `KS_CALL` | The main program is compiled also when nothing moves |
| `lib add` named `lib update`, which did nothing | The named command works |

## Rules

| Rule | Detail |
| --- | --- |
| Which bytes count | This catalogue's release, `src/released_packages.txt` (catalog/440.1, 473.1, 755.1; closed), or `released.txt` of the catalogue |
| Which folders | `kscript/` ids at `libraries/kscript-x` or `kscript-x` (web starter). Never one from GitHub |
| A changed or extra file | The folder stays, `reason: changed` |
| After the move | The copy has a pin, as one from `lib add` |

## Checks

| Command | Result |
| --- | --- |
| `cargo test --features host,lsp,mcp,fmt,debug,ide,fast-build --test it -- library_updates::` | 17 passed (macOS arm64) |
| `tools/starter_upgrade.py` with the 0.16.0 binary | web, fullstack, api, app update and pass their tests |
| The same against the build of 251cc215 | web, fullstack, api and issues fail |

## Gaps

| Gap | Detail |
| --- | --- |
| The issues starter of 0.16.0 | Its own code no longer compiles with the new libraries. `lib update` says so and needs `--anyway` |
| Releases after 0.17.0 | Their starters need `released.txt` in the catalogue (kscript-libraries) |
| Linux x64 download path of the tool | Runs in CI only, not run here |
