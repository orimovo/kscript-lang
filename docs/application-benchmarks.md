# HTTP issue report comparison, 16 December 2026

[Measurement plan](performance.md#measurement-plan) · [Runner](../benchmarks/application/run.py) · [Run A](../benchmarks/application/report-a.json) · [Run B](../benchmarks/application/report-b.json)

**135,168 timed responses passed across two runs.** With eight clients, Go delivered the most HTML reports in both runs. KScript used less resident memory than either peer. Writing a fixed layout with escaped text improved KScript throughput over repeated template evaluation in every trial series. The single-client JSON result on the KScript VM warrants investigation.

This is a **pre-integration snapshot** on a shared Linux x64 i9-11950H with 16 logical CPUs, 30.6 GiB RAM and the powersave governor. Builds were running alongside these short probes. One-minute load averages ranged from 8.93 to 9.97 at the start and end of the runs. For example, Go's HTML throughput at eight clients varied from 4,338 to 17,027 requests/s between starts in run A. Repeat on a dedicated host before attributing a regression to a specific change or sizing a service.

## What the servers do

The [KScript](../benchmarks/application/issues.kscript), [Go](../benchmarks/application/issues.go) and [PHP](../benchmarks/application/issues.php) handlers use six synthetic issues. Each report filters open or closed records, counts matches and sums their points. The HTML page also escapes the viewer header and renders three titles, IDs and scores, including quotes, markup and Unicode. Each batch alternates the two states. The JSON endpoint returns the two integer totals. A separate `/health` route in the same application replies with `ok`.

The [client](../benchmarks/application/client.go) checks every timed response against independent expected bytes, HTTP status, byte length, connection close, MIME type, cache policy and security headers. The candidate and peers return matching protections. The baseline adapter used a shorter header set and a different HTML content security policy, which the checker verifies separately. Each start also checks missing routes, invalid filters, duplicate query parameters and a disallowed method. A timeout, truncated response, conflicting header or incorrect answer aborts the experiment.

## Throughput

Each cell gives **run A / run B** in verified requests per second. Before and after refer to the CLI and its matching library catalogue together. KScript used its default one worker. Go used the default net/http scheduler. PHP used one CLI server process with `-n -d expose_php=0`.

| Route | Clients | Standalone before | Standalone after | VM before | VM after | Go | PHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Health | 1 | 5,630 / 5,918 | 4,970 / 5,992 | 4,982 / 6,709 | 4,661 / 5,950 | 4,482 / 3,814 | 2,879 / 2,695 |
| JSON | 1 | 5,190 / 4,109 | 3,925 / 5,460 | 5,290 / 4,701 | 4,254 / 3,846 | 3,710 / 3,916 | 2,469 / 2,667 |
| HTML | 1 | 3,944 / 4,911 | 3,923 / 4,247 | 4,488 / 3,969 | 3,844 / 4,635 | 3,823 / 4,042 | 2,582 / 2,663 |
| Health | 8 | 8,712 / 15,959 | 7,278 / 15,802 | 7,386 / 17,557 | 7,966 / 13,901 | 7,269 / 14,327 | 2,957 / 3,988 |
| JSON | 8 | 9,298 / 13,061 | 8,967 / 13,707 | 8,216 / 13,679 | 8,873 / 11,027 | 9,338 / 12,993 | 3,432 / 3,086 |
| HTML | 8 | 5,692 / 8,793 | 5,841 / 8,391 | 6,906 / 7,803 | 6,296 / 9,478 | 7,768 / 14,691 | 2,662 / 4,383 |

Single-client JSON throughput on the candidate VM fell **19.6% and 18.2%** from baseline. For standalone the direction reversed between runs. Recheck the VM's per-request allocations and header construction with isolated CPU time, retaining every response check. The change includes both the host and libraries.

### Fixed HTML layout

The KScript-only control at `/issues-template` calls `html.render` for the heading and each row. At `/issues` the literal markup is fixed and the handler calls `html.escape` on each string before inserting it into a text node. All other insertions are integers. Both routes must produce the same bytes and headers. This shortcut applies only to this known layout. Attribute, script and URL contexts need their own validation.

| Candidate | Clients | Template requests/s | Fixed requests/s | Change |
| --- | ---: | ---: | ---: | ---: |
| Standalone | 1 | 1,897 / 2,669 | 3,923 / 4,247 | +107% / +59% |
| VM | 1 | 2,046 / 2,862 | 3,844 / 4,635 | +88% / +62% |
| Standalone | 8 | 3,168 / 3,508 | 5,841 / 8,391 | +84% / +139% |
| VM | 8 | 2,710 / 3,824 | 6,296 / 9,478 | +132% / +148% |

### HTML latency and server footprint

Latencies below are in microseconds with eight clients. Resident memory includes shared pages. The runner samples Linux `smaps_rollup` after each batch. The peak column is the median process high-water mark from `VmHWM` across four starts, covering **all routes**. Ready time measures process launch to a successful health reply, including polling at 1 ms intervals on a warm filesystem. Executable size excludes other files such as the source modules used by the VM or PHP. Go used `-trimpath -ldflags="-s -w"`.

| Engine | Median µs | p95 µs | p99 µs | Median RSS KiB | Peak KiB | Ready ms | Executable bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Standalone before | 809 / 778 | 4,699 / 1,519 | 7,923 / 3,682 | 3,636 / 3,636 | 3,638 / 3,636 | 2.67 / 2.01 | 1,230,512 |
| Standalone after | 814 / 710 | 4,218 / 1,739 | 6,065 / 5,554 | 3,680 / 3,616 | 3,684 / 3,620 | 1.95 / 1.97 | 1,231,088 |
| VM before | 799 / 790 | 3,149 / 2,019 | 5,220 / 4,819 | 6,044 / 5,964 | 6,050 / 5,968 | 4.27 / 4.34 | 10,758,032 |
| VM after | 794 / 691 | 4,128 / 1,485 | 7,551 / 3,184 | 6,192 / 6,180 | 6,194 / 6,186 | 4.27 / 4.04 | 10,773,336 |
| Go | 405 / 317 | 3,508 / 1,109 | 7,824 / 2,559 | 14,420 / 14,734 | 14,798 / 14,866 | 5.26 / 3.19 | 5,935,367 |
| PHP | 2,279 / 1,745 | 8,844 / 2,470 | 10,954 / 2,562 | 16,022 / 16,126 | 16,086 / 16,198 | 12.28 / 10.93 | 6,129,232 |

## Reproduce and check

The four archived comparisons used the [runner at e81bc82](https://github.com/orimovo/kscript-lang/blob/e81bc8209c7420b46ab04f80f111dee76e3c7948/benchmarks/application/run.py). The current runner creates web projects with `kscript make app --web app`. For the earlier runner fingerprint the verifier requires a pinned SHA-256 of the entire report, encoded as compact JSON with sorted keys. The archived KScript handler used an assertion to check response delivery. Its replacement throws a named error if delivery fails. The verifier accepts the older handler only for those four pinned reports and checks the current handler against the reviewed migration digest. New measurements require the current runner and handler fingerprints. Each pair must use the same protocol.

Verify the archived comparisons offline. The Python verifier checks the source hashes, expected requests, batch sizes, positive timings and calculated statistics. It compares the recorded artifact identities across runs. The client test injects invalid responses. The Python tests alter copies of the measurements to check that the verifier fails.

```sh
python3 -B benchmarks/application/run.py --verify benchmarks/application/report-a.json benchmarks/application/report-b.json
python3 -B benchmarks/application/test_run.py
go test benchmarks/application/client.go benchmarks/application/client_test.go
php -n -l benchmarks/application/issues.php
```

To run a fresh comparison on Linux supply two trusted developer CLIs with host support, the `make app` command and their matching catalogues. To repeat the original measurements with the older CLIs use the runner from `e81bc82`. Both measured development builds report 0.1.5, built with Rust 1.91.1 and features `host,ide,debug,mcp,fast-build`. The pre-integration CLI SHA-256 is `0f8c0890efcf7c3f2e7a76b05f507c2958a47d7193d4dbf34d28b89867e7770e`. The baseline CLI starts with `221ce73ad998`. The catalogue digests start with `ca3b06476b02` before and `a3d716bafadf` after. HTTP changed from 0.2.1-rc.4 to 0.2.1-rc.5 and HTML from 0.2.2 to 0.2.3. The raw files record complete digests of tools, locks, applications and sources. The measurements used Go 1.27.5, PHP 8.4.22 and Python 3.14.4.

```sh
out=$(mktemp -d)
for series in a b; do
  python3 -B benchmarks/application/run.py \
    --before "$BASE_CLI" "$BASE_CATALOGUE" --after "$CLI" "$CATALOGUE" \
    --output "$out/report-$series.json"
done
python3 -B benchmarks/application/run.py --verify "$out/report-a.json" "$out/report-b.json"
```

The runner creates temporary projects, locks their imports and builds the standalone servers before timing. It uses loopback HTTP/1.1 with a fresh connection per request and no TLS. After preflight and 32 warmups per route, each series rotates engine, route and concurrency order over four starts and three batches of 128 requests per combination. This gives 1,536 checked timings per cell per run. Throughput divides total requests by summed batch wall time, including client validation. Individual latencies run from connect through EOF, excluding response validation. The reports contain the raw timings, per-start rates and nearest-rank tail latencies.

## Integrated compiler repeat

[Repeat A](../benchmarks/application/report-integrated-a.json) and [repeat B](../benchmarks/application/report-integrated-b.json) with the compiler at `f3aecfe` (CLI digest `c460c79815be`, catalogue `5456eb6e3cd0`) checked a further 135,168 responses using the same protocol. The Linux machine was still shared. One-minute load averages ranged from 8.57 to 9.01. The table gives verified requests per second in each run.

| Route | Clients | Standalone before | Standalone after | VM before | VM after | Go | PHP |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Health | 1 | 6,831 / 7,645 | 6,343 / 6,986 | 6,515 / 7,437 | 6,284 / 7,119 | 4,854 / 5,635 | 3,307 / 3,492 |
| JSON | 1 | 6,260 / 6,940 | 5,997 / 6,198 | 6,153 / 6,783 | 5,857 / 5,997 | 4,941 / 5,337 | 3,132 / 3,498 |
| HTML | 1 | 5,589 / 5,795 | 4,989 / 5,661 | 5,327 / 5,753 | 4,819 / 5,061 | 4,718 / 5,322 | 3,055 / 3,164 |
| Health | 8 | 18,668 / 17,834 | 19,323 / 18,676 | 18,604 / 19,454 | 17,140 / 18,085 | 17,987 / 21,233 | 4,825 / 4,752 |
| JSON | 8 | 13,562 / 15,291 | 14,275 / 13,801 | 13,736 / 13,802 | 13,867 / 13,612 | 17,060 / 20,987 | 4,662 / 5,113 |
| HTML | 8 | 11,459 / 10,951 | 10,717 / 10,918 | 10,631 / 10,796 | 9,599 / 10,703 | 16,900 / 19,041 | 4,461 / 4,859 |

The standalone app led Go and PHP on every single-client route in both runs. At eight clients Go led on HTML and JSON, and the health lead changed hands. On concurrent HTML the standalone app used 3,664 / 3,660 KiB median RSS against 14,584 / 14,370 KiB for Go. The integrated VM's one-client JSON throughput was 4.8% and 11.6% below baseline. That is a smaller gap than the first pair of runs, with the same direction. Retain the stronger response headers and compare per-request work under controlled CPU load before attributing the difference.

Verify the repeats as a pair. The verifier checks the matching binary and catalogue digests across both files.

```sh
python3 -B benchmarks/application/run.py --verify benchmarks/application/report-integrated-a.json benchmarks/application/report-integrated-b.json
```

## Open comparisons

Measure the complete issue tracker with real persistence, authenticated access, writes, jobs and upstream calls on disposable data. Include framework peers such as Laravel, Node and a released KScript build, per-request allocation profiles, TLS, connection reuse and long-running load at a common p99 limit. The [database rendering proposal](../SUGGESTIONS.md#3-render-simple-rows-directly-into-escaped-output) still needs cursor, cancellation and error-path tests. These measurements exercise a read-only in-memory report and leave those checks open.
