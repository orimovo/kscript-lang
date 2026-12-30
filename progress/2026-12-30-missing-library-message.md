# One error for missing libraries

30 December 2026.

⚠️ A library whose folder is not there was `KS_IMPORT_PATH`, "Expected a local path inside the package without links". It is now `KS_LIBRARY_MISSING`. The error names every declared library that is missing in `packages`, leaves out those that `lib get --omit` excluded, and says what brings them back: `kscript lib update NAMES` for what KScript installed, git for your own.

Check: `cargo test --locked --features host,ide,fast-build --test it -- missing_libraries:: labels::`.

Not checked by hand: the editor, Windows, macOS.
