# Linux builds and HTTP, 16 December

We tested [7860ba3](https://github.com/orimovo/kscript-lang/commit/7860ba394f4ebdc10a39a88648538184e8a56596) on an AMD EPYC 9354 Linux x64 machine with Go 1.27.5, PHP 8.5.4 CLI and Rust 1.91.1. This development build still reports 0.1.5. The [raw samples](../evidence/2026-12-16/results.json) identify executables by SHA-256.

## Builds and execution

The [seven-workload comparison](../benchmarks/build/compare.py) produced the expected output for each program and each edit. KScript led Go in all 63 median and 49 p95 comparisons in this run. These are small standalone workloads. Both toolchains and the filesystem were warm. KScript packaged checked operations with its prebuilt runtime. Go used its usual standard library cache and stripped output. First builds used a fresh directory and compiler process. For structural edits KScript kept a compiler session open while Go ran a new build command. Each edit added a branch and changed the expected result.

| Range of medians across the seven workloads | KScript | Go |
| --- | ---: | ---: |
| First build, five builds | 2.86–3.45 ms | 154–186 ms |
| Structural edit, five edits | 0.78–1.15 ms | 151–226 ms |
| Execution, 30 launches | 0.85–1.52 ms | 2.86–5.15 ms |
| Peak RSS, separate 30 launches | 412–644 KiB | 1,980–2,268 KiB |
| Stripped application | 507,936–863,680 bytes | 1,515,680–1,548,448 bytes |

### Comparison with the 0.1.5 release

[Direct paired runs](../benchmarks/build/paired.py) alternated the candidate and published developer CLI in the same directory with identical inputs. Over 20 first builds per workload the candidate took 0.13–0.44 ms longer at the median, a 4.8–17.6% regression. Over 100 launches per workload the median execution difference ranged from 20 microseconds faster to 36 microseconds slower. Peak RSS moved by −18 to +24 KiB. Six programs grew by 3,008 bytes and the scalar startup program shrank by 4,096 bytes. A separate, sequential comparison was more sensitive to host load. The paired result is the better estimate of the change. First-build cost remains open.

The developer CLI on this host grew from 8,324,128 to 10,446,960 bytes. It now also carries templates for host-enabled GNU applications. Locally the static minimal production CLI measured 1,975,000 bytes against a 2,000,000-byte budget. Neither the registry nor the services executable is linked into this CLI.

## HTTP

The [loopback probe](../benchmarks/http/load.py) opens a fresh HTTP/1.1 connection to `/health` per request. Each cell represents 8,192 validated responses across four trials. All recorded batches passed. The PHP comparison uses its single-process CLI server. Go uses its own scheduler. KScript runs with either one or four workers. Rates include connection handling, request parsing and response headers. This route uses no database, identity provider, TLS or reverse proxy. Do not extrapolate it to a Laravel application or production network.

| KScript workers | Clients | KScript standalone | KScript VM | Go | PHP CLI |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 5,082 | 5,179 | 3,616 | 4,429 |
| 1 | 8 | 14,638 | 15,718 | 20,438 | 10,235 |
| 4 | 1 | 4,558 | 4,639 | 3,937 | 4,556 |
| 4 | 8 | 25,834 | 27,310 | 20,191 | 11,160 |

With four workers and eight clients, standalone p95 latency was 509 µs versus 720 µs for Go and 899 µs for PHP. Median sampled RSS was 3,908 KiB versus 14,448 and 19,860 KiB. With four workers and one client, PHP had the lower p95 at 277 µs versus 308 µs for standalone. The two-request-per-second difference in that row is too small to treat as a lead.

Earlier trials of the explicitly static musl runtime slowed down as worker counts grew. GNU builds handled concurrent requests better on this machine. Allocator contention is a hypothesis. Some exploratory load-client runs timed out, so their partial results were discarded. Both final one- and four-worker runs completed. GNU host applications require a compatible glibc environment. For static deployment select `--target x86_64-unknown-linux-musl` and measure that binary under the intended load.

## One-worker recheck

The [follow-up data](https://github.com/orimovo/kscript-lang/tree/main/evidence/2026-12-16/http) cover 262,144 verified responses. Each row used eight concurrent clients, four rotating trials and fresh loopback connections. Each file also includes a one-client run. Go used its default HTTP server throughout. The worker setting applies to KScript. The Go process could use all available cores.

| Machine | KScript workers | Standalone requests/s | VM requests/s | Go requests/s | PHP CLI requests/s | Standalone / Go p95 (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| EPYC 9354 A | 1 | 18,867 | 18,643 | 17,851 | 10,477 | 818 / 981 |
| EPYC 9354 B | 1 | 19,593 | 20,179 | 17,579 | 10,574 | 612 / 1,002 |
| i9-11950H | 1 | 29,267 | 31,009 | 38,762 | 11,556 | 381 / 300 |
| i9-11950H | 4 | 53,344 | 53,312 | 38,358 | 11,488 | 176 / 306 |

Both KScript modes led on throughput and p95 in the two EPYC runs. Go had lower median latency there, 321 and 332 µs against standalone's 346 and 349 µs. The one-worker comparison reversed on the i9. The EPYC host had substantial variability. During development some closely spaced probes timed out. We spaced the final pairs to allow older connections to drain. These short HTTP/1.1 probes cover a health check. They do not measure HTTPS, keep-alive, database workloads or sustained capacity.

The [stream host](../src/system.rs) can coalesce single-frame writes on Linux and flush on write shutdown. The optional socket dependency is used in the developer VM and Linux host templates. The source-emitted Rust path remains independent. The HTTP library parses a content length once and defers constructing error results. Five pure templates remained byte-identical. The GNU web executable grew by 20,600 bytes to 1,230,512 bytes. Its median sampled RSS was 3,534 and 3,530 KiB on EPYC, against 14,408 and 14,144 KiB for Go.

The measured development snapshot used CLI `28f4925f`, catalogue `09e77a2d`, HTTP source `202c0894` and web executable `a901ddfc`. The same web executable and lock ran on both systems. Later editor and live component checks changed the development kit. The [offline verifier](../evidence/2026-12-16/verify.py) checks complete hashes, inputs and calculated results.

## Reproduce

Run the offline verifier from the checkout with `python3 -B evidence/2026-12-16/verify.py`. It checks expected answers, fixtures, compiler identities, sample counts and calculated results. To repeat on Linux x64, place the developer executable in `$CLI`, the published 0.1.4 production executable in `$BASE`, the 0.1.5 developer executable in `$PREVIOUS` and the matching preview catalogue in `$CATALOG`. Use absolute paths.

```sh
python3 -B benchmarks/build/compare.py --kscript "$CLI" --baseline "$BASE" --fast --target x86_64-unknown-linux-musl --builds 5 --samples 30 > results.json
python3 -B benchmarks/build/paired.py "$CLI" "$PREVIOUS" > pairs.json
folder=$(mktemp -d)
cp benchmarks/http/* "$folder/"
cp "$CLI" "$folder/kscript"
cp "$CATALOG" "$folder/kscript-libraries-v1.json"
cd "$folder"
python3 -B bench.py --build
python3 -B load.py --workers 4 --output load-4.json
python3 -B load.py --workers 1 --output load-1.json
```
