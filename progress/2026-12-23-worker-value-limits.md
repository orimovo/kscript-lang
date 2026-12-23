# Value limits for a worker

Unreleased, `host` builds; compiler, manifest and runtime change, security-relevant. The root `kscript.json` can raise the list, map and text limits of one named background worker with `"workers": {"solve.kscript": {"items": N, "textMiB": N, "memoryMiB": N}}` ([rules](../docs/security.md#value-limits-for-a-worker)). It needs a reviewed lock and `--deadline`, and refuses every listener. All limits elsewhere are unchanged, including what enters or leaves the worker. New code: `KS_MEMORY_LIMIT`.

Peak resident memory, release build on macOS arm64:

| Program | `memoryMiB` | Peak | Ends |
|---|---|---|---|
| 4.7M item list, by index | 512 | 149 MiB | normally |
| 4.2M character text and its characters | 512 | 147 MiB | normally |
| 8M item list, one operation | 2,048 | 247 MiB | normally |
| 5M lists of two | 2,048 | 849 MiB | normally |
| 5M short texts | 2,048 | 464 MiB | normally |
| map of 5M keys | 2,048 | 578 MiB | normally |
| 8M lists of one, one operation | 2,048 | 1,352 MiB | normally |
| 5M maps of one key | 2,048 | 1,892 MiB | `KS_MEMORY_LIMIT` |
| 8M item copies until stopped | 2,048 | 2,052 MiB | `KS_MEMORY_LIMIT` |
| 60 MB texts until stopped | 2,048 | 2,122 MiB | `KS_MEMORY_LIMIT` |
| 5M lists of two, low bound | 256 | 199 MiB | `KS_MEMORY_LIMIT` |

Check: `cargo test --locked --features host,fast-build --test worker_limits`. Not run: Linux and Windows measurements. Open: `map`, `filter`, `sortBy` and `push` copy the list for each added item, so a large list has to be built by index.
