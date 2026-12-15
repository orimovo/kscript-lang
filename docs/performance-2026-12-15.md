# Linux performance of KScript 0.1.3

On 15 December 2026, [commit 3cf85a8](https://github.com/orimovo/kscript-lang/commit/3cf85a8802ff7190010fe4a3849eec66fc3d73b1) recorded faster process medians than Go and PHP in all seven workloads on both execution paths. It did so in two independent series on one 16-vCPU AMD EPYC 9354 Linux x64 host. A [separate GitHub-hosted run](https://github.com/orimovo/kscript-lang/actions/runs/49633424991) also recorded 14 of 14 faster medians per peer. **Go still led on default build time, peak memory for short processes and startup p95 against the VM.** These are small programs on warm filesystems. No measurement covers a full application or proves a general language ranking.

The [data file](../evidence/2026-12-15/epyc.json) contains the process and memory samples, checked HTTP summaries, build probes, compiler versions and hashes. Each pair below is series A / B on the dedicated host. Go 1.27.5, PHP 8.5.4 with `-n`, Rust 1.91.1 and Python 3.14.4 were used for this comparison.

## Fresh processes

The [benchmark runner](../benchmarks/agent.py) rotated all four engines. Each series checked 900 timed launches plus 30 untimed preflights, including two KScript-only controls that repeat conversions. The VM loads source and emits JSON. PHP parses the script. Go and standalone KScript are prebuilt. The square sums and short periodic inputs can be reduced algebraically. The recurrence and varying indices are separate controls with dependencies between iterations. The type case uses a small repeating set of usernames with 10,000 IDs and ten uses per record. The [optimizer limits](performance.md#limits-on-loop-optimizations) matter when interpreting this result.

The [footprint pass](../benchmarks/footprint.py) made 840 more verified launches, with GNU time measuring each child’s peak RSS. Size compares stripped native applications. The production CLI compiled on this host was 1,970,608 bytes. Each standalone executable was smaller than the equivalent stripped Go executable. Go used less peak RSS on every short-lived workload.

### Median process time in milliseconds

| Workload | VM | Standalone | Go | PHP |
| --- | ---: | ---: | ---: | ---: |
| Startup | 2.396 / 2.328 | 1.794 / 1.733 | 3.408 / 3.229 | 13.552 / 12.770 |
| Squares, 100k | 2.338 / 2.368 | 2.043 / 1.969 | 3.288 / 3.319 | 16.144 / 15.927 |
| Squares, 1M | 2.485 / 2.353 | 2.099 / 1.949 | 3.725 / 3.705 | 39.650 / 39.160 |
| Periodic text | 2.634 / 2.562 | 1.987 / 2.021 | 5.507 / 5.586 | 34.516 / 34.179 |
| Integer recurrence | 2.744 / 2.746 | 2.344 / 2.669 | 3.859 / 3.735 | 15.001 / 14.894 |
| Varying text | 3.273 / 3.134 | 3.682 / 3.552 | 5.920 / 5.916 | 34.985 / 37.302 |
| ID and username | 2.715 / 2.713 | 4.991 / 4.827 | 5.956 / 6.481 | 22.115 / 23.752 |

### 95th percentile process time in milliseconds

| Workload | VM | Standalone | Go | PHP |
| --- | ---: | ---: | ---: | ---: |
| Startup | 6.516 / 5.079 | 2.728 / 3.483 | 6.046 / 4.841 | 17.569 / 16.896 |
| Squares, 100k | 3.588 / 4.091 | 2.373 / 2.943 | 6.270 / 16.103 | 18.865 / 19.581 |
| Squares, 1M | 3.458 / 3.062 | 3.145 / 2.822 | 6.819 / 7.537 | 44.153 / 47.742 |
| Periodic text | 4.209 / 3.452 | 2.566 / 2.443 | 9.830 / 9.375 | 38.681 / 38.607 |
| Integer recurrence | 3.622 / 3.658 | 2.763 / 4.090 | 6.411 / 9.917 | 17.356 / 17.491 |
| Varying text | 4.585 / 5.791 | 6.689 / 4.212 | 12.114 / 11.306 | 46.010 / 42.531 |
| ID and username | 3.457 / 3.420 | 5.991 / 5.898 | 9.439 / 10.104 | 26.057 / 25.797 |

### Median peak RSS and stripped app sizes

| Workload | VM KiB | Standalone KiB | Go KiB | PHP KiB | Standalone bytes | Go bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Startup | 4282 | 2384 | 1980 | 16914 | 431,128 | 1,515,680 |
| Squares, 100k | 4346 | 3164 | 1980 | 17032 | 756,520 | 1,515,680 |
| Squares, 1M | 4318 | 3158 | 1980 | 17036 | 756,520 | 1,515,680 |
| Periodic text | 4366 | 3240 | 1988 | 17136 | 771,816 | 1,523,872 |
| Integer recurrence | 4304 | 3244 | 1980 | 16998 | 758,112 | 1,515,680 |
| Varying text | 4352 | 3298 | 1988 | 17220 | 771,744 | 1,523,872 |
| ID and username | 4314 | 3282 | 2268 | 17524 | 789,072 | 1,548,448 |

## Persistent HTTP

The [HTTP load test](../benchmarks/http/load.py) used four KScript workers, Go net/http and the single-process PHP CLI server. Each response required HTTP 200, security headers and exactly two bytes of body. A new loopback connection was opened per request. Across the two series all 131,072 timed responses passed, with 8,192 requests for each engine and client count in each series. RSS is the median of post-batch samples. The worker counts and server implementations differ. This health check excludes TLS, databases, remote networks and application traffic.

| Clients | Engine | Requests/s | p50 µs | p95 µs | p99 µs | RSS KiB |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | VM | 2,770 / 3,258 | 233 / 218 | 1,065 / 771 | 2,542 / 1,832 | 5,254 / 5,288 |
| 1 | standalone | 2,937 / 3,183 | 237 / 227 | 900 / 723 | 2,080 / 1,821 | 3,934 / 3,944 |
| 1 | Go | 2,483 / 2,580 | 294 / 297 | 1,079 / 949 | 2,068 / 1,914 | 13,020 / 13,088 |
| 1 | PHP | 3,718 / 3,954 | 208 / 212 | 457 / 391 | 1,358 / 1,105 | 19,758 / 19,916 |
| 8 | VM | 12,578 / 14,779 | 393 / 345 | 1,589 / 1,395 | 2,656 / 2,267 | 5,226 / 5,242 |
| 8 | standalone | 12,364 / 14,626 | 399 / 347 | 1,606 / 1,331 | 2,733 / 2,222 | 3,906 / 3,940 |
| 8 | Go | 10,090 / 12,181 | 502 / 446 | 1,879 / 1,486 | 3,610 / 2,597 | 14,130 / 14,516 |
| 8 | PHP | 8,473 / 8,948 | 786 / 760 | 1,872 / 1,705 | 3,233 / 2,805 | 19,812 / 19,816 |

Both KScript modes led the eight-client measurements for throughput, p95, p99 and memory. PHP led on single-client throughput and latency. In series A Go also had lower single-client p99 than either KScript mode.

## Edited builds

The [build probe](../benchmarks/build/README.md) measured five matched changes after warmup. Median builds took 2,565.88 ms with the default compiler and 251.20 ms with Go. Emitting Rust, including startup and JSON, took 3.67 ms. Reusing a runtime archive reduced median builds to 723.06 ms after 2,636 ms of setup. This experiment leaves the parser and grammar unchanged.

A separate [operand experiment](../evidence/2026-12-15/operands.py) on `c5538c6` changed only one integer offset. It reused the runtime **and** a previously compiled application body after validating the emitted shape and both archive hashes. The optimized entry point rebuilt in 87.56 / 90.79 ms versus 216.46 / 226.28 ms for Go, after about 2.9 s of setup. Structural changes invalidate this reuse. It is a fixture-specific experiment outside the compiler. To reproduce, copy the probe to the same relative path in a clean `c5538c6` checkout, build the production CLI and run `python3 -B evidence/2026-12-15/operands.py`.

## Reproduction

Use a clean checkout at the measured revision, the listed tools and GNU time. Run each measurement separately. The first production build supplies the program and build comparisons. The HTTP build needs host support and the explicit [HTTP RC catalogue](https://github.com/orimovo/kscript-libraries/releases/tag/catalog/12.1). Verify its SHA-256 against the published checksum and set `KSCRIPT_CATALOG` to the absolute path of the JSON file before use. Stable installations still select the stable catalogue.

```sh
cargo build --release --locked --no-default-features
python3 -B benchmarks/agent.py --samples 30 --out target/run-a
python3 -B benchmarks/agent.py --samples 30 --out target/run-b
python3 -B benchmarks/footprint.py --samples 30 > target/footprint.json
python3 -B benchmarks/build/reuse.py > target/reuse.json
cargo build --release --locked --features host --bin kscript
work=$(mktemp -d)
cp benchmarks/http/* target/release/kscript "$work/"
cp "$KSCRIPT_CATALOG" "$work/kscript-libraries-v1.json"
cd "$work"
python3 -B bench.py --build
python3 -B load.py --workers 4 --output run-A.json
python3 -B load.py --workers 4 --output run-B.json
```

## Separate static linking experiment

The following results used the Rust `x86_64-unknown-linux-musl` standard library for the CLI and emitted Rust. The checked programs and compiler options otherwise stayed the same. This target is experimental. The 2,077,368-byte CLI exceeds the current 2,000,000-byte Linux gate. Default release settings are unchanged.

Run `rustup target add x86_64-unknown-linux-musl` and `cargo build --locked --release --no-default-features --target x86_64-unknown-linux-musl`. Pass the resulting CLI to both Python scripts with `--kscript`. For this experiment only, put a temporary rustc wrapper first on PATH that runs the original rustc executable with `--target=x86_64-unknown-linux-musl` and forwards all arguments. Remove that PATH override after measuring.

### Median process time in milliseconds

| Workload | VM | Standalone | Go | PHP |
| --- | ---: | ---: | ---: | ---: |
| Startup | 1.448 / 1.422 | 1.029 / 0.991 | 3.534 / 3.551 | 13.889 / 13.156 |
| Squares, 100k | 1.564 / 1.570 | 1.005 / 0.968 | 3.380 / 3.192 | 16.439 / 16.218 |
| Squares, 1M | 1.616 / 1.641 | 1.158 / 1.086 | 3.610 / 3.729 | 37.486 / 38.204 |
| Periodic text | 1.682 / 1.687 | 1.192 / 1.106 | 5.878 / 5.782 | 35.253 / 35.812 |
| Integer recurrence | 1.888 / 1.847 | 1.644 / 1.512 | 3.643 / 3.713 | 15.034 / 14.475 |
| Varying text | 2.476 / 2.593 | 3.066 / 3.110 | 5.899 / 5.901 | 36.484 / 37.794 |
| ID and username | 1.865 / 1.627 | 4.673 / 4.621 | 6.174 / 5.650 | 21.925 / 22.523 |

### 95th percentile process time in milliseconds

| Workload | VM | Standalone | Go | PHP |
| --- | ---: | ---: | ---: | ---: |
| Startup | 3.313 / 2.173 | 1.548 / 1.415 | 6.855 / 5.818 | 15.564 / 16.923 |
| Squares, 100k | 1.943 / 2.023 | 1.662 / 1.470 | 5.235 / 5.684 | 22.434 / 19.634 |
| Squares, 1M | 2.146 / 2.704 | 2.399 / 1.862 | 4.937 / 5.293 | 40.727 / 44.111 |
| Periodic text | 2.312 / 2.369 | 2.534 / 2.343 | 9.027 / 8.506 | 40.139 / 39.485 |
| Integer recurrence | 2.529 / 2.593 | 2.687 / 3.116 | 8.679 / 4.837 | 18.233 / 16.151 |
| Varying text | 3.979 / 3.797 | 4.089 / 4.594 | 9.671 / 7.234 | 40.194 / 44.975 |
| ID and username | 3.293 / 2.253 | 6.124 / 5.890 | 8.130 / 9.386 | 25.701 / 26.085 |

### Median peak RSS and stripped app sizes

| Workload | VM KiB | Standalone KiB | Go KiB | PHP KiB | Standalone bytes | Go bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Startup | 1658 | 404 | 1980 | 16906 | 520,824 | 1,515,680 |
| Squares, 100k | 1776 | 588 | 1980 | 17020 | 856,696 | 1,515,680 |
| Squares, 1M | 1776 | 596 | 2108 | 17012 | 856,696 | 1,515,680 |
| Periodic text | 1776 | 610 | 1988 | 17140 | 873,080 | 1,523,872 |
| Integer recurrence | 1776 | 612 | 1980 | 17036 | 860,792 | 1,515,680 |
| Varying text | 1776 | 604 | 1988 | 17172 | 873,080 | 1,523,872 |
| ID and username | 1776 | 606 | 2268 | 17514 | 885,368 | 1,548,448 |

## Static linking with ThinLTO

Using thin link-time optimization and one code generation unit for the static CLI brought it down to 1,946,264 bytes. The Rust flags used to compile applications stayed the same as in the preceding musl trial. Each KScript backend had lower median peak RSS, process median and p95 than Go in every workload here. This is an experimental Linux x64 result. It leaves other platforms, deployment compatibility and application build latency open. It does not change the official GNU/Linux release.

**This variant failed the broader release budgets on the local Linux x64 machine.** The first run passed 47 of 49 checks. VM interpolation took 60.88–60.94 ms against a 55 ms ceiling, and mixed formatting took 20.59–20.60 ms against 18 ms. A second run passed 46 of 49. Native interpolation also crossed its 48 ms ceiling at 48.07–48.24 ms. The ordinary build passed all 49. These are separate workloads from the seven comparisons above. Keep this variant outside the installer while the runtime maintainers investigate formatting costs. The local binary and the performance host binary matched in size and differed in SHA-256. On the local machine the static version won 13 of 14 medians against Go in both series. Its standalone ID and username workload took 5.01 / 5.07 ms versus Go at 3.99 / 4.03 ms. The tables below show the dedicated machine only.

To repeat on the release commit, copy the linked script into the same relative path in that checkout. Install the Rust target above and run `sh benchmarks/build/musl.sh` from the repository root. The [script](../benchmarks/build/musl.sh) builds a separate CLI and allocation meter, applies the same budgets to this variant and collects two 30-round process reports plus a separate memory report in `target/musl-thin`. Only its child processes have the target override. The script returns a failing status after collecting the comparison reports if a budget was exceeded.

### Median process time in milliseconds

| Workload | VM | Standalone | Go | PHP |
| --- | ---: | ---: | ---: | ---: |
| Startup | 1.655 / 1.204 | 1.097 / 0.905 | 4.640 / 2.663 | 14.997 / 11.849 |
| Squares, 100k | 1.618 / 1.501 | 1.196 / 0.936 | 4.163 / 2.721 | 17.017 / 14.164 |
| Squares, 1M | 1.803 / 1.329 | 1.078 / 0.890 | 4.544 / 3.052 | 39.383 / 33.267 |
| Periodic text | 1.727 / 1.489 | 1.315 / 0.994 | 6.565 / 4.770 | 38.838 / 28.661 |
| Integer recurrence | 2.085 / 1.763 | 1.738 / 1.423 | 4.560 / 3.202 | 16.492 / 13.026 |
| Varying text | 2.686 / 2.422 | 3.206 / 2.792 | 6.761 / 5.036 | 40.162 / 33.126 |
| ID and username | 1.659 / 1.658 | 4.582 / 4.571 | 5.594 / 5.070 | 21.798 / 21.101 |

### 95th percentile process time in milliseconds

| Workload | VM | Standalone | Go | PHP |
| --- | ---: | ---: | ---: | ---: |
| Startup | 3.419 / 2.142 | 1.788 / 1.490 | 11.821 / 3.879 | 21.570 / 14.500 |
| Squares, 100k | 2.181 / 2.492 | 3.253 / 1.241 | 13.060 / 4.764 | 27.119 / 16.283 |
| Squares, 1M | 3.728 / 2.115 | 3.914 / 1.295 | 11.386 / 3.954 | 46.648 / 39.153 |
| Periodic text | 3.150 / 1.898 | 2.626 / 1.668 | 9.021 / 6.080 | 47.049 / 35.416 |
| Integer recurrence | 3.202 / 3.306 | 3.403 / 1.937 | 9.930 / 3.860 | 24.032 / 16.154 |
| Varying text | 3.948 / 3.145 | 5.041 / 3.758 | 16.676 / 6.338 | 48.149 / 37.454 |
| ID and username | 2.512 / 2.529 | 6.054 / 4.990 | 8.130 / 6.122 | 24.234 / 23.521 |

### Median peak RSS and stripped app sizes

| Workload | VM KiB | Standalone KiB | Go KiB | PHP KiB | Standalone bytes | Go bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Startup | 1584 | 392 | 1980 | 16886 | 520,824 | 1,515,680 |
| Squares, 100k | 1616 | 608 | 1980 | 17022 | 856,696 | 1,515,680 |
| Squares, 1M | 1596 | 596 | 1980 | 17032 | 856,696 | 1,515,680 |
| Periodic text | 1608 | 616 | 1988 | 17146 | 873,080 | 1,523,872 |
| Integer recurrence | 1572 | 612 | 1980 | 17032 | 860,792 | 1,515,680 |
| Varying text | 1638 | 600 | 1988 | 17182 | 873,080 | 1,523,872 |
| ID and username | 1760 | 608 | 2268 | 17526 | 885,368 | 1,548,448 |
