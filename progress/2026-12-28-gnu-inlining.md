# GNU release image size

The K4 deployed gate in run 52260902461 measured 2,212,936 bytes after
fa3a9255, above the 10% limit against 2,005,864. Keep provider variables
and all checks. Limit LLVM inlining in the x86-64 GNU release image only.

A local proxy using Rust 1.95 and x86_64-unknown-linux-musl, four-byte
alignment, a 262144-byte slot and rust-lld with identical code folding
measured 2,431,680 bytes at threshold 225, 2,420,664 at 200 and 2,372,368
at 160. Build the host image crate with cargo rustc --lib --package
kscript-image --frozen --profile image --features host --target
x86_64-unknown-linux-musl -- -Cllvm-args=-align-all-functions=2
-Cllvm-args=-inline-threshold=160 and link src/image_template.rs.
This is an experiment only. The musl release settings do not change.
Use both package-growth workers on GitHub for the GNU result and compare
the startup, memory, per-request costs and sizes reported by tools/deployed.py.
