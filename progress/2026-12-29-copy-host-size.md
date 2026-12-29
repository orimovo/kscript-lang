# Store the copy host once in compressed form

[The production check](https://github.com/orimovo/kscript-lang/actions/runs/52542186627/job/162562932503)
measured 2,944,192 bytes against the 2,942,368-byte glibc ceiling. The budget,
release flags and language features stay unchanged.

The compiler now uses its existing source codec for the copy prototype.
The 7,158 bytes of `src/host.rs` occupy 2,706 packed bytes. Only emitting
the Rust source decodes them. Unlike the standalone templates, the copy
host keeps comments, indentation and blank lines. The regression checks
the original source in both recursive modes. It failed on the uncompressed
representation. The integration test still builds and runs emitted Rust
and compares grants, outcomes and audit records with the VM.

On macOS with Rust 1.95.0 the Linux x64 musl build went from 2,894,280
bytes at `a1402f4c` to 2,890,056 bytes. The glibc build went from 2,944,144
to 2,940,000 using the same flags, `x86_64-unknown-linux-gnu`, Clang and
an Ubuntu x64 sysroot. The local glibc reference differs from CI by
48 bytes. The hosted glibc check and its timing budgets remain the
acceptance gate.

Reproduce the tests and the static build with Rust 1.95.0 and the musl
target installed.

```sh
cargo test --locked --bin kscript backend::tests
cargo test --locked --bin kscript pack_codec::tests
cargo test --locked --test it copy::
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
RUSTFLAGS='-D warnings -Cllvm-args=--inlinehint-threshold=50 -Cllvm-args=--inline-threshold=25' \
cargo build --locked --release --target x86_64-unknown-linux-musl --bin kscript
wc -c target/x86_64-unknown-linux-musl/release/kscript
```
