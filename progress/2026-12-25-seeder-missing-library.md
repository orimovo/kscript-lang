# A plain seeder says which library to add

`kscript make seeder NAME` wrote a file that imports `kscript/database` without saying so. It now lists it as missing, as the window and component templates do.

Check: `cargo test --test it -- make` with the CI features. `make::a_plain_seeder_says_which_library_it_needs` failed before the change.
