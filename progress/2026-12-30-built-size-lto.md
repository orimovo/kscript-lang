# A built program's runtime is optimised as one program, and has a maximum size

The runtimes that Cargo builds for programs with host calls are now linked with link-time optimisation (`profile.image` and `-Clto=fat` in `build.rs`). Optimisation level and overflow checks are as before. A `--fast` program on Linux x64 has a maximum of 2,000,000 bytes, and its size baseline moves down to 1,859,328.

This fulfils the shrinking task that ran until 15 January 2027. No feature, check or speed is given up.

## Size of the web starter built with `--fast`, and time to build the compiler

GitHub runners, run 52771609066, Rust 1.95.0, main `0947831` before and after. The time is one `cargo build --release --features host,fast-build` from an empty target, the shorter of two.

| Platform | Before | After | Change | Build before | Build after |
| --- | ---: | ---: | ---: | ---: | ---: |
| Linux x64 glibc | 2,198,480 | 1,859,328 | -15.4% | 162 s | 171 s |
| Linux x64 musl | 2,198,480 | 1,859,328 | -15.4% | 147 s | 158 s |
| Linux ARM64 | 2,037,528 | 1,707,472 | -16.2% | 162 s | 163 s |
| Windows x64 | 1,901,056 | 1,777,664 | -6.5% | 259 s | 272 s |
| Windows ARM64 | 1,787,904 | 1,648,128 | -7.8% | 254 s | 255 s |
| macOS ARM64 | 2,035,760 | 2,035,760 | 0 | 236 s | 189 s |
| macOS x64 | 2,160,080 | 2,160,080 | 0 | 361 s | 322 s |

macOS builds this runtime without Cargo, so nothing changes there. Its build times differ between runners.

## The same on every platform

| Check | Result |
| --- | --- |
| One compiler builds the same program twice | Same bytes, before and after |
| Two builds of the compiler build the same program | Same bytes on Linux and macOS. ⚠️ Different on Windows, before and after alike |
| A program that fails on a list index, an overflow and a `throw`, in nested functions | The same error names, places and calls before and after |

## Speed

Instructions on Linux x64 with `tools/deployed.py`, main `77b4dd2`: 1 to 3% fewer for each request and 2% fewer to start. Not measured on other platforms.

## Not taken

| Setting | Size | Instructions for each request |
| --- | ---: | ---: |
| Optimise for size | -10.1% | +20 to +21% |
| Inline threshold 100 | -5.8% | +3 to +4% |
| Inline threshold 50 | -8.4% | +4 to +5% |
| No overflow checks | +0.3% | -1% |
