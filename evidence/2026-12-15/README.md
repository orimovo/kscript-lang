# Evidence for the 15 December performance suggestions

[Suggestions](../../SUGGESTIONS.md) · [Contribution format](../../CONTRIBUTING.md) · [Performance protocol](../../docs/performance.md)

## Verify the recorded numbers

From the repository root, run `python3 -B evidence/2026-12-15/verify.py`. It reads only local JSON and CSV with Python's standard library. The verifier checks pair order, medians, sample counts, nonzero observations, HTTP errors and SQL counters. It recalculates the reported deltas. It cannot independently verify that a capture was made on the stated host.

## Checked arithmetic, shared text and tool selection

Run `python3 -B evidence/2026-12-15/check_scalar.py` for the [latest process measurements](../../docs/performance.md#earlier-comparison-with-go-and-system-php). It checks the paired samples at `067ffb5` and `3bfb5c0` against the earlier binary digest and matches the final trial to the Go and PHP comparison files. The [tool profiles](tool-profiles.json) at `4ddac12` form a separate experiment. The verifier checks the recorded application digests and byte counts, then recomputes peak RSS medians and installed size savings. See [the reproduction commands](../../docs/performance.md#tooling-and-server-footprint) to collect new samples.

## Rust interpolation trial

[Baseline source](https://github.com/orimovo/kscript-lang/tree/2ed93b37737a7b21e0f0ca57a49947fa4f78805b) · [Trial diff](interpolation.patch) · [Input](interpolate.kscript) · [First samples](samples.json) · [Repeat samples](replay-samples.json) · [Runner](replay.py)

Tested on Linux x86-64 with Rust 1.91.1, release overflow checks enabled. Each row records a zero-based pair number, build, all nine sorted warm VM observations, their median and one native process wall time in nanoseconds. The two runs used the same development machine. The verifier uses nearest-rank p95 over 30 observations per build. Each paired change is trial divided by baseline minus one, with the median taken before rounding. The second run measured −31.2% VM time and −33.5% native wall time. Peak RSS, allocation counts and cross-host variation were not recorded.

To repeat, review the patch and runner, then use Linux with Git, tar, Python 3, Rust 1.91.1, the pinned Git object and the locked Cargo dependencies already cached. The script builds and executes code from that revision in two temporary directories. It checks both outputs for every pair. It exits if the destination exists. Compilation is outside the timed sections.

```sh
python3 -B evidence/2026-12-15/replay.py /tmp/kscript-interpolation-new.json
python3 -B evidence/2026-12-15/verify.py /tmp/kscript-interpolation-new.json
python3 -B evidence/2026-12-15/verify.py evidence/2026-12-15/replay-samples.json
```

The patch is the exact measured experiment. It duplicates a value-size guard. A production implementation should share that logic and verify the resource and value error distinctions described in the suggestion.

## Application evidence from the Go prototype

[Individual HTTP measurements](http.csv) · [Run metadata and SQL counts](runs.json) · [Disconnect tests](disconnects.json) · [Completed write counters](writes.json)

These are numeric extracts from Linux x86-64 experiments with a separate C# parser and Go 1.25.14 backend. They support reanalysis. The original VM images, generated binaries and full runner are outside this repository. The experiments cannot be rebuilt from these extracts alone. No Rust server ran. The measurements do not establish Rust performance or justify a change in default runtime.

The generator used KScript.Syntax at `dd2a1b3726b0ef25196f6bdcbb60421af670c891` in the original KScript repository. The fixtures are based on the [application benchmark](https://github.com/orimovo/kscript/tree/dd2a1b3726b0ef25196f6bdcbb60421af670c891/benchmarks/application) with additional ordered ten-row and atomic CRUD routes in isolated copies. PostgreSQL 17 had four CPUs, the load generator three, and the delayed upstream one. Each server received 16 connections separately. Four rounds reversed and rotated order. Each timed sample followed one second of warm-up. The captures include CPU steal, which varied on the shared VM.

- `drivers` ran the same generated application with pgx 5.7.6 defaults (`goks`), pgx exec mode (`no_cache`) and database/sql with lib/pq 1.10.9 (`gopq`). Three seconds per sample. The `go` column is handwritten Go. The `pr` entry is a .NET native prototype with PR 1226 applied.
- `improved` measured HTML, external calls and JWT for two seconds per sample. Compare `gofast` with `goks` in the same round. The changed build combines three optimisations. Each route exercises a different change. The CSV includes all peers and rounds from both experiments.
- `field` supplies the original before and after row counts only. The initial run left 55 rows, and the driver suite left another 149. Exclude both CRUD results. HTTP errors alone missed unfinished operations. In the disconnect test each row is [service, before, after, difference] after three one-second bursts. The revised `gofinal` build added zero rows. A separate set of 64 completed requests recorded 64 calls per statement.

CSV units are successful requests per second, latency in milliseconds, application CPU in microseconds per request, proportional set size in MiB and application CPU steal in percent. The JSON proof pairs are [SQL calls, rows returned] for three preflight requests. Source SHA-256 values identify the original run files before extraction. No connection credentials, application payloads, host addresses or executable files are included.

### Revised Go comparison

The `final` suite uses a fresh PostgreSQL database, two seconds per timed sample and the same 16 clients. It compares the revised Go backend (`gofinal`) with the frozen full native KScript baseline, the experimental PR 1226 build and five external servers. Each write record gives round, server, rows before and rows after a CRUD sample. At four application CPUs all 32 CRUD checks started and ended at zero. The revised backend had the highest median throughput in six of seven workloads. Handwritten Go led external calls. This measures the experimental Go server, with no equivalent Rust HTTP implementation tested.

At eight CPUs the revised Go build led five workloads. It placed third for CRUD and second for the external API. All 32 additional CRUD samples started and ended at zero rows. The revised comparison recorded 7,451,899 timed requests across both CPU counts with zero reported HTTP errors. The eight-CPU external results were close (1,416 requests/s full native, 1,414 generated Go, 1,406 handwritten Go). The samples do not establish a repeatable lead there.
