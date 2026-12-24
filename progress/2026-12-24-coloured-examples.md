# Guide examples are checked and coloured

- Examples that need a service grant, a test file or the block above them were plain text.
- `tests/docs_drift.rs` now takes `kscript service`, `kscript test` and `kscript more`, so they are checked and highlighted.
- `KS_NAMING` is ignored for these: a `view`, `orm` or `component` declaration is warned about the capital it requires. Not fixed here.
- Check: `cargo test --features ide --test it -- docs_drift` with the pinned catalogue.
