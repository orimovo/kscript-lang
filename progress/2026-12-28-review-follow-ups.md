# Small follow-ups from the security reviews

`kscript css --components` run by hand replaces only a new file or one that it
made, as `kscript serve` does. Docs now say what headers `test` and `prod`
take, that `sortKeys` drops the choice of `jsonAs`, how to read a visitor's
record, and that an update replaces the `LICENSE` of a GitHub package.

Left: a `compile_error!` for `kscript_socket_test_clock` in a release (the
test host images are built without debug assertions, so it needs another mark).

Check: `cargo test --test it -- stylesheets`.
