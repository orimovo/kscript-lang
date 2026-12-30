# `kscript update` brings `kscript-services` too

Where `kscript-services` is installed, `update` adds the newest release's to the folder of that release, after its lists ([rules](../docs/install.md#the-libraries)).

| What | Rule |
| --- | --- |
| Which one runs | That of the highest release above the installed one that this `kscript` is in the range of and that has it. Else the installed one |
| Check | Against the signed index at the download and on the bytes of each start, which run from a private copy |
| Missing | The installed one, with one line. Something else in its place is an error |
| `deploy` | Tag and digest of the Linux program of the same release. ⚠️ The lock does not record them, and the plan says so |
| Uninstall | Removes what KScript wrote in `registry/`, and the three lists in `bin/` that it missed before. The store and foreign files stay |

```sh
cargo test --features host,ide newest::
cargo test --features host,ide local_service
```

Not run: a released build that starts a fetched program, Windows, macOS.
