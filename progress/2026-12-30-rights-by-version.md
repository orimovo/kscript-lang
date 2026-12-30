# Rights by version and withdrawn libraries

30 December 2026. The loader reads `kscript-rights-v2.json` and `kscript-withdrawn-v1.json` from the newest release that the computer accepted ([rules](../docs/security.md#rights-that-no-line-of-kscriptjson-gives)). No command fetches a newer release yet, and no published release names these lists yet.

After review: one unreadable entry (a reason, or a right that this compiler does not know) no longer blocks the other libraries, the packages list is read only when versions are shown, and other bytes under a withdrawn version give a warning.

Also from the last review: the file name in the line of a replaced copy is quoted.

Checks: `cargo test --locked --features host,ide,fast-build --bin kscript -- library_copy:: listed:: newest::`.

Gaps: the installed setup does not copy the new lists yet, so an installed KScript does not see them. A build with the publisher's key, the editor, Windows and macOS were not run.
