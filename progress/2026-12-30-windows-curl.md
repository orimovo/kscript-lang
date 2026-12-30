# Downloads on Windows

30 December 2026. KScript started the curl of Windows with an empty environment. Without `SystemRoot` it has no network: `curl: (6) Could not resolve host` for a name, `curl: (7)` even for 127.0.0.1. So no signed list and no library arrived on Windows. One place now starts it, with that variable and no other, and a failed download gives the number that curl ended with.

Found by the end-to-end run on a Windows runner, which also showed that `SystemRoot` alone is enough. The other programs that KScript starts were read: git, a library's program and the sandbox of the assistant pass it on, and PowerShell keeps its environment.

The released 0.22.1 has the same code in `releases.rs`, so by reading, `kscript build --app` for another system and fetching another release fail on Windows. `kscript update` runs PowerShell, which keeps its environment.

Check: `cargo test --features host,ide curl::`, which makes a real request, on Windows in CI.
