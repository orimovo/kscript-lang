# `kscript update` brings the newest signed libraries

The developer `kscript update` now takes the newest signed `catalog/N.M` release of kscript-libraries, with its `kscript-services`, without a new CLI release ([what a person sees](../docs/install.md#update-the-libraries)).

## Design

| Point | Choice |
| --- | --- |
| Where | In the CLI. Through the setup program, every library update would have run a download that the publisher's signature does not cover |
| Commit | A set is written to `libraries/.stage` and renamed to `libraries/VERSION/N.M` |
| Readers | `catalogue::library_dir`: the newest intact set above the one in `bin`, else `bin`. Catalogue, rights, editor file and services come from that one folder |
| Setup | Carries the newest fetched set that the new `kscript` accepts into `bin`, so the tag does not drop |

## Checks

| Check | Command |
| --- | --- |
| Reader rule, updater, update flow | `cargo test --all-features --bin kscript -- catalogue:: update:: rights::` |
| Installed CLI reads sets, setup carries them | `python3 -B tests/signed_catalogue.py` |
| Uninstall removes sets | `python3 -B tests/installer/uninstall.py` |

## Gaps

* On Linux and macOS nothing tells that `kscript-services` runs, so only Windows refuses, as setup does.
* Starting `kscript` checks that a set's `kscript-services` is there, not its bytes. They are checked before each start of the service and by `kscript update`.
* When a new release cannot run the fetched set, setup installs its own catalogue, which is older than that set, and says so.
* Nothing but the host adapter and rights checks tests newer services against an older compiler.
* Not run: Windows, macOS, `uninstall.ps1`, and a download from GitHub by a CLI with the real key.
