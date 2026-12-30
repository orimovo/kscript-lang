# Loading a library line without a path

30 December 2026. Second part of one library at a time ([rules](../docs/packages.md#libraries-without-a-path)). No command writes such a line yet.

Checks: `cargo test --locked --features host,ide,fast-build --bin kscript library_copy::`.

Gaps: the signed packages list as a second proof and the withdrawn list are not read yet, because nothing publishes them. The signature check is its own until `catalogue::verified` is on main. The editor, a released build with the publisher's key, Windows and macOS were not run. `a_replacement_keeps_permissions_and_leaves_nothing_behind` fails here as root, also without this change.
