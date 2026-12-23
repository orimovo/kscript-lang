# Value limits for a worker

Unreleased, `host` builds; compiler, manifest and runtime change, security-relevant. The root `kscript.json` gives one named background worker a memory budget with `"workers": {"solve.kscript": {"memoryMiB": N}}`. Its list, map and text limits follow from that one number ([rules](../docs/security.md#value-limits-for-a-worker)). It needs a reviewed lock and `--deadline`, and refuses every listener. All limits elsewhere are unchanged, including what enters or leaves the worker. New code: `KS_MEMORY_LIMIT`.

Peak resident memory, release build on macOS arm64:

| Program | `memoryMiB` | Peak | Ends |
|---|---|---|---|
| 4.7M item list, by index | 512 | 149 MiB | normally |
| 4.2M character text and its characters | 512 | 147 MiB | normally |
| 8M item list, one operation | 2,048 | 247 MiB | normally |
| 5M lists of two | 2,048 | 849 MiB | normally |
| 5M short texts | 2,048 | 465 MiB | normally |
| map of 5M keys | 2,048 | 578 MiB | normally |
| 8M lists of one, one operation | 2,048 | 1,352 MiB | normally |
| 5M maps of one key | 2,048 | 1,892 MiB | `KS_MEMORY_LIMIT` |
| 8M item copies until stopped | 2,048 | 2,051 MiB | `KS_MEMORY_LIMIT` |
| 60 MB texts until stopped | 2,048 | 2,122 MiB | `KS_MEMORY_LIMIT` |
| 2M lists of two, least budget | 64 | 54 MiB | `KS_MEMORY_LIMIT` |
| 16 MB texts, least budget | 64 | 80 MiB | `KS_MEMORY_LIMIT` |

Check: `cargo test --locked --features host,fast-build --test worker_limits`. Not run: Linux and Windows measurements. Open: `map`, `filter`, `sortBy` and `push` copy the list for each added item, so a large list has to be built by index.
