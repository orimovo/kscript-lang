# kscript make keeps its own copy

- Fixed: a `kscript make` that started beside another could remove the other's temporary copy, between the creation of its `.held` file and the lock. The other command then failed with `KS_CREATE`. The file now takes its name after the lock, as in `kscript new`.
- Check: `cargo test --features ide --bin kscript -- a_copy_is_held_from`.
