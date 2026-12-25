# Every package reads the clock and draws random bytes

Decided 25 December (user): no right, `"host"` entry, flag or lock review for these two. [Rules](../docs/security.md#clock-and-environment).

| Change | Detail |
| --- | --- |
| `hostClock` | Any package may call it. An old `"host": ["clock"]` is accepted and asks nothing of callers |
| `hostRandom(count)` | New. 1 to 65,536 bytes as hex, `/dev/urandom` or `ProcessPrng` |
| `hostSetClock(at)` | New. `kscript/clock` only, inside `kscript test` |
| Libraries | `kscript/clock` and `kscript/random`, in kscript-libraries |
| Parity | 01-085, 01-086, 02-045, 02-073, 04-060, 10-017, and 14-019 through the test clock |

`getrandom` 0.3.4 is a new dependency, on Windows with `host` only. Calling `ProcessPrng` directly needs `unsafe`, which the crate forbids.

Check: `cargo test --features host,testing,lsp,docs --test it -- clock_env:: library_bundles::`. In kscript-libraries: `python3 -B tests/clock.py KSCRIPT`.

Gaps:

- Not run on Windows or Linux from this Mac.
- A `--native` build on Windows stops `hostRandom` with `KS_ENTROPY`.
- `examples` of the libraries are checked here from the first pinned catalogue that holds them (`NEXT` in `tests/docs_drift.rs`).
- `src/seal.rs` still draws its Windows key from `RandomState`. `getrandom` could replace it.
- An independent security review is still to come.
