# Concurrent reads in parallel

**22 December · plan step 11, concurrent reads in `parallel` (reads slice 5, unreleased, `host` builds; compiler, runtime and host change, security-relevant).** The file, provider and Redis reads of a block start together on up to three helper threads, in `kscript run`, `serve` and both standalone builds ([rules](../docs/processes.md#reading-ahead)). The caller still evaluates every entry in order.

| ⚠️ Changes | |
| --- | --- |
| More is sent | A later entry's reads can go out although an earlier one fails |
| Order | The reads of a block reach a server in any order |
| Slow serial servers | Outside a request, a server that answers one read at a time can meet the 5 s limit in a block |
| Processes | Up to three more provider processes, inside the limit of 32 |

Four reads a block, macOS arm64, release build, median of 7:

| Read | In order | Block |
| --- | --- | --- |
| Redis, 20 ms reply | 100.7 ms | 26.9 ms |
| Redis, 5 ms reply | 31.3 ms | 8.9 ms |
| File, 200 kB | 183 µs | 164 µs |
| File, 100 B | 50 µs | 70 µs |

Checked on macOS arm64: `cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --bins --tests`, `cargo test --locked --features parallel-exec,host --bin kscript --test parallel --test parallel_reads`, `cargo test --locked --no-default-features --bins --test parallel --test parallel_reads`, clippy with every feature. `block_editor` (`scoped_navigation_resolves_only_eligible_exports`) and `profiles` fail here with and without the change: both need an installed catalogue. An independent security review found seven defects, one of them serious (a site under `kscript run` kept a failed block for its next request). Six are fixed with regressions; the 5 s limit is kept and documented. Found on the way, not changed: a native program that nests about 240 calls with 120 local lists overflows the main stack, also in order. Not run: the real `kscript-services`, a real Redis server, Linux or Windows locally.
