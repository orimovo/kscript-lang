# The HTTPS options are kept from scripts

`--https`, `--tls-cert`, `--tls-key` and `--redirect-http` are options of
KScript, so `main` takes no parameter of these names (`src/words.rs`). Without
this, `every_option_in_the_help_is_kept_from_scripts` failed on `main`.

Check: `cargo test --test it -- script_arguments`.
