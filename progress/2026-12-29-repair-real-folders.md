# Repair of a package change takes real folders only

Area: package resolver (`src/lib_change.rs`).

Before it moves anything, the repair of a `lib` change that did not end requires `libraries/.change/old`, `new` and each `old/<package>` to be missing or real folders. It gives `KS_IMPORT_PATH` otherwise and changes nothing.

Regression: `library_updates::a_repair_moves_real_folders_only`. It failed before the change.

```sh
cargo test --locked --features ide --test it -- library_updates::
```

Not run: Windows, where this test is left out.
