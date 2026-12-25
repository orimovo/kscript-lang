# Check time grew with calls times source size

`Module::host_adapter()` took a SHA-256 of the library's whole source at every ask, and once more for each reviewed version with the same parts. The compiler asks for every right and function body of a library, so the work was about calls times bytes.

Now `Module.source` keeps its digest beside the text (`src/modules/source.rs`). Each module owns its own. Any way to a changeable text forgets it. There is no table by name or path, and nothing is shared between builds.

## Measured

The app of `io::vm_and_standalone_serve_each_connection_with_a_fresh_handler`, `kscript check web.kscript --locked`. Base is main `55283bd7`. Libraries: main has kscript/http rc.6, train (`511a750`) has rc.13.

| | Main libraries | Train libraries |
| --- | ---: | ---: |
| Instructions before (Callgrind, Linux arm64) | 1,724,931,069 | 3,841,735,091 |
| Instructions after | 71,761,610 | 88,414,729 |
| `check` before, macOS | 138.4 ms | 286.7 ms |
| `check` after | 10.3 ms | 11.9 ms |
| VM start before, macOS | 132.9 ms | 284.5 ms |
| VM start after | 12.9 ms | 14.0 ms |

SHA-256 was about 96% of the instructions before. It was not among the five largest functions after.

## Checks

| Check | Result |
| --- | --- |
| `modules::source::tests::twice_the_functions_is_at_most_twice_the_digest_work` | Bytes read for digests: 502,800 then 2,025,600 without the repair (fails), 5,028 then 10,128 with it |
| `modules::source::a_changed_source_has_the_digest_of_its_new_text` | Passes |
| Unit tests `modules::` and `catalogue` | 55 pass |
| Integration tests with `reviewed` in the name | 4 pass |
| `check` output, old and new binary, both apps: unchanged, changed library files, a host call in the app, with and without a lock | Identical. A changed adapter is still refused |

Not run here: the full suite, the library tests, Linux x86_64 and Windows. CI runs them.

## Profile it again

macOS `sample` gave no output on this machine, even for `sleep`. Callgrind in a Linux container with a release build that keeps symbols worked:

```sh
CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
  cargo build --release --features host,lsp --bin kscript
valgrind --tool=callgrind target/release/kscript check web.kscript --locked
```
