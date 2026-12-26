# `kscript version`

Parity rows 15-059 and 15-060. Per-project versions are back: the open question of 15-059 is answered yes. Guide: [switching versions](../docs/install.md#switching-versions). Rules: [security](../docs/security.md#kept-versions).

| Changed | Where |
| --- | --- |
| `version`, `list`, `install`, `use`, `pin`, `unpin`, `remove`, `KSCRIPT_USE`, `--install-version` | `src/versions.rs`, developer CLI only |
| An application's kscript.json takes `"kscript"`: a release or a series, not covered by a lock | `src/modules/manifest.rs`, every profile |
| Uninstall removes kept versions | `uninstall.sh`, `uninstall.ps1` |

⚠️ Differences from the old KScript

| Old | Now |
| --- | --- |
| A project or `KSCRIPT_USE` downloaded a missing version by itself | It stops with `KS_VERSION_MISSING` |
| Any release could be pinned | A release without `kscript version` cannot read the setting, `pin` refuses it |
| `pin` kept comments | A native kscript.json has no comments. Everything else stays as written |

| Production command, x64 musl, local build with `rust-lld` | Bytes |
| --- | ---: |
| main `16fc5a46` | 2,892,736 |
| With this | 2,894,464 |

## Checked

| What | Result |
| --- | --- |
| `tests/versions.rs`, unit tests of `src/versions.rs`, `src/modules/manifest.rs` | Pass on macOS ARM64 |
| `python3 -B tests/installer/uninstall.py` | Pass, without built installers |
| A download from GitHub and a real installer run through `kscript version install` | Not run: tests are offline |
| Windows, `uninstall.ps1` | Not run on this computer |

Not built: `version set` (a project's own version number), `version list --available`.
