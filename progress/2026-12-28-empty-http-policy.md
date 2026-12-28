# K4 · Skip empty HTTP policy lookups

The starter has no HTTP policy. In the reviewed HTTP adapters 0.3.0-rc.16 and
rc.17, a literal call to `listed` then returns a fresh empty list. The new
`errorPage()` in rc.17 returns empty text in the same case. The compiler
binds those calls normally and emits their empty values. An active debugger,
any policy (including environment headers), dynamic arguments and other
adapters retain the calls. Adapter review, grants and locks are unchanged.

Run with `KSCRIPT_CATALOG` pointing to a catalogue with each adapter.

```sh
cargo test --locked --features host,debug,fast-build --test it -- a_program_without_an_address other_libraries_keep
cargo build --release --locked --features host,fast-build --bin kscript
python3 -B ../kscript-libraries/tests/http_policy.py "$PWD/target/release/kscript"
python3 -B tools/deployed.py --kscript target/release/kscript --backends fast
```

The two Rust tests passed on macOS arm64 with the pinned catalogue and a
local catalogue using current Libraries sources. The Libraries policy suite
passed. A loopback probe with rc.17 checked VM and fast builds, HTML and text
requests, and the presence and absence of an error page. Only the HTML request
with a configured page got custom content. No response exposed the failure body.

For a local comparison against d12767d7, use `tools/deployed.py`'s generated
starter with the above release flags. For each route alternate the two fast
executables over seven pairs. Subtract instructions for five requests from
those for 1,005 requests and divide by 1,000. With rc.17 the median for health
went from 924,728 to 920,737 and the page from 1,401,352 to 1,388,377.
The samples overlap. These local counts do not establish the Linux Cachegrind
result or a latency improvement. The full Linux gate remains to be verified.
