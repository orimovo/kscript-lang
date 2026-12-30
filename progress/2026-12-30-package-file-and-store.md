# The package file and the shared store

30 December 2026. First part of one library at a time. Nothing uses either yet, so no command behaves differently.

| Part | Rule |
| --- | --- |
| `src/package_file.rs` | `package.kspkg`: the publisher's signature on line 1, then the package bytes in one encoding. The signature covers name, version, digest, size and the SHA-256 of the bytes, and is asked for before anything is parsed |
| `src/store.rs` | `KSCRIPT_STORE` or `~/.kscript/store`, one file for each version, placed by one rename. Read without following a link or waiting on a pipe. Written only into a folder of this user that others cannot write to |

Also from the review of the missing-library message: a linked folder on the way stays `KS_IMPORT_PATH`; the help quotes the project's paths, escapes characters that change reading direction and names a few.

Checks: `cargo test --locked --features host,ide,fast-build --bin kscript -- package_file:: store::` and `--test it missing_libraries::`. `every_released_package_fits` needs `KSCRIPT_CATALOG` to name the released catalogue.

Gaps: the signature check of the publisher is passed in by the caller and is not wired yet. Windows and macOS not run.
