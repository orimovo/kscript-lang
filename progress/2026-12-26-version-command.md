# `kscript version`

Parity rows 15-059 and 15-060. Per-project versions are back: the open question of 15-059 is answered yes. Guide: [switching versions](../docs/install.md#switching-versions). Rules: [security](../docs/security.md#kept-versions).

| Changed | Where |
| --- | --- |
| `version`, `list`, `install`, `use`, `pin`, `unpin`, `remove`, `KSCRIPT_USE`, `--install-version` | `src/versions.rs`, developer CLI only |
| An application's kscript.json takes `"kscript"`: a release or a series, not covered by a lock | `src/modules/manifest.rs`, every profile |
| Uninstall removes kept versions and what a stopped install left | `uninstall.sh`, `uninstall.ps1` |
| A process that KScript starts of itself keeps the release of its parent | `this_program` in `src/main.rs` |

⚠️ Differences from the old KScript

| Old | Now |
| --- | --- |
| A project or `KSCRIPT_USE` downloaded a missing version by itself | It stops with `KS_VERSION_MISSING` |
| Any release could be pinned | A release without `kscript version` cannot read the setting, `pin` refuses it |
| `pin` kept comments | A native kscript.json has no comments. Everything else stays as written |

| Production command, x64 musl, local build with `rust-lld` | Bytes |
| --- | ---: |
| main `16fc5a46` | 2,892,736 |
| With this, on that main | 2,894,464 |
| With this and main `528f537c` merged | 2,894,752 |

## Checked

| What | Result |
| --- | --- |
| `tests/versions.rs`, unit tests of `src/versions.rs`, `src/modules/manifest.rs` | Pass on macOS ARM64 |
| `python3 -B tests/installer/uninstall.py` | Pass, without built installers |
| A download from GitHub and a real installer run through `kscript version install` | Not run: tests are offline |
| Windows, `uninstall.ps1` | Not run on this computer |

## Security read at `c5df45de`, repaired

| Finding | Now |
| --- | --- |
| A file took the pin of the folder you are in | It takes that of its own project |
| A project could choose an old release | Floor `PROJECT_OLDEST`, `0.18.0` |
| KScript's own child processes chose again | They get `KSCRIPT_USE` |
| A series or `latest` found no release, as every release is a prerelease | Candidates are told by name |

⚠️ `PROJECT_OLDEST` expects the first release with this command to be `0.18.0`. If `0.18.0` is cut without it, raise the constant to `0.18.1`.

Not built: `version set` (a project's own version number), `version list --available`.
