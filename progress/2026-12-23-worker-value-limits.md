# Value limits for a worker

Unreleased, `host` builds; compiler, manifest and runtime change, security-relevant. The root `kscript.json` can raise the list, map and text limits of one named background worker with `"workers": {"solve.kscript": {"items": N, "textMiB": N, "memoryMiB": N}}` ([rules](../docs/security.md#value-limits-for-a-worker)). It needs a reviewed lock and `--deadline`, and refuses every listener. All limits elsewhere are unchanged, including what enters or leaves the worker. New code: `KS_MEMORY_LIMIT`.

Peak resident memory, release build on macOS arm64:

RSS_TABLE

Check: `cargo test --locked --features host,fast-build --test worker_limits`. Not run: Linux and Windows measurements. Open: `map`, `filter`, `sortBy` and `push` copy the list for each added item, so a large list has to be built by index.
