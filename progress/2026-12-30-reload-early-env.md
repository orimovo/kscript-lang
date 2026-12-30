# A save of `.env` made while `serve` starts is taken over

Follows [the early save](2026-12-30-reload-early-save.md). The watcher took its digest of the `.env` files when it started, not when the program's settings were read. A save in between was in the digest, so the first look found no change and the old values stayed until the next save.

The process now keeps a digest of each `.env` file as it first reads it, and the watcher starts from those. A save after that read differs, at the cost of one extra reload at the start where a file changed between two reads of it.

```sh
cargo test --locked --features host,ide,fast-build --bin kscript -- reload::
```

Run on Linux: the command, `tests/reload.py` of kscript-libraries, and a site that shows one setting with `.env` saved once at each of 60 moments spread over its start. Before the change 29 saves were lost, after it none. The new test fails without the change. Not run: macOS and Windows.
