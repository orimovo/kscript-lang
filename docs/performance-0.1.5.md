# KScript 0.1.5 builds and standalone applications

[Performance methodology](performance.md) · [How the builder works](compiler.md#self-contained-builds) · [Verify the data](../evidence/2026-12-15/preview5/verify.py)

The developer CLI now packages a checked program with a prebuilt runtime. This removes the Rust compilation and linking step from everyday builds. The tradeoff is a larger developer installation and a change in how the resulting applications execute. The previous optimizing backend is still available with `--native`.

## What we measured

On a dedicated Linux x64 AMD EPYC 9354 machine, we compared seven workloads with Go 1.27.5. These cover startup, two square sums, repeating text, a recurrence, varying text and validated types. All builds use warm tools and filesystems. Go keeps its standard library cache. The [runner](../benchmarks/build/compare.py) alternates the order, checks program output and records the tool versions, input hashes and individual samples.

- **First build** includes starting the compiler in a new source directory and writing the executable. Both languages start a fresh process. A fresh directory avoids timing a relink of an unchanged Go package.
- **Structural rebuild** adds a guarded increment and changes the expected result on each of five edits. KScript keeps one build session open and rechecks the source and locks. Go runs `go build` with its normal cache. The first session request is recorded separately.
- **Execution** starts a new process each time. Both the original and edited applications must return the expected result. Peak resident memory uses a separate pass with GNU time. Executable sizes exclude debug symbols in both languages.

These small programs fit the smallest runtime slots. Larger applications can step up to a 256 KiB or 16 MiB payload slot. The results do not predict performance for a whole website, a cold build machine or another processor.

## Public release

We downloaded and verified [0.1.5](https://github.com/orimovo/kscript-lang/releases/tag/v0.1.5) and repeated the comparison using the Linux x64 developer ZIP. Its CLI is 8,324,128 bytes. The separate static production CLI is 1,946,328 bytes. The [raw release data](../evidence/2026-12-15/preview5/published.json) identifies the measured executable by SHA-256.

Each cell shows **KScript / Go**. Times are medians in milliseconds from five builds, five structural edits and 30 process launches. The memory column gives median peak RSS for 30 separate launches of each original application.

| Workload | First build | Rebuild | Execution | Peak KiB |
| --- | ---: | ---: | ---: | ---: |
| Startup | 3.235 / 172.291 | 0.843 / 175.037 | 0.834 / 2.867 | 392 / 1,980 |
| Squares, 100k | 2.867 / 165.438 | 0.824 / 168.763 | 0.690 / 2.540 | 636 / 1,980 |
| Squares, 1M | 2.786 / 175.712 | 0.997 / 181.761 | 0.944 / 3.419 | 612 / 1,980 |
| Repeating text | 2.960 / 187.828 | 0.824 / 163.323 | 1.029 / 5.633 | 632 / 1,988 |
| Recurrence | 3.055 / 179.704 | 0.816 / 176.025 | 1.348 / 3.144 | 634 / 1,980 |
| Varying text | 2.959 / 187.409 | 0.980 / 184.947 | 1.682 / 5.401 | 626 / 1,988 |
| Validated types | 2.959 / 178.208 | 1.022 / 183.867 | 1.187 / 5.203 | 636 / 2,268 |

The published build led Go across all 63 medians and 49 p95 comparisons. The stripped executables measured 512,032–860,672 bytes for KScript and 1,515,680–1,548,448 bytes for Go. This comparison measures complete standalone applications. The KScript runtime executes the packaged operations, while Go compiles its application code to machine instructions.

## Repeated measurements

The [first run](../evidence/2026-12-15/preview5/candidate.json) used 30 launches per workload and the [repeat](../evidence/2026-12-15/preview5/repeat.json) used 80, each with a separate memory pass. Both used the developer CLI built from [f541523](https://github.com/orimovo/kscript-lang/commit/f541523e3782328c1dc33a9570c7a37624f8bcc8) on the measurement host. The release commit changes only how a test supplies a temporary directory on macOS.

KScript led Go in all 63 median comparisons and 49 p95 comparisons in each run. There are nine metrics per workload. Executable size for the original program and the first session request have one observation each. For the five-build samples, the reported p95 is the maximum. It is a weak estimate of tail performance.

The [compiler memory pass](../evidence/2026-12-15/preview5/memory.json) measured five separate first builds per workload. Median peak RSS ranged from 4,992 to 5,808 KiB for KScript and 54,684 to 55,712 KiB for Go. GNU time reports the high-water mark for a process. It does not sum simultaneous allocations across workers.

## Where 0.1.4 still leads

In the public release run, five of seven execution medians were slower than the released 0.1.4 production compiler's applications, by less than 0.1% to 3.5%. The smaller square sum used 16 KiB more peak RSS. Varying text ran 41% faster and validated types ran 76% faster.

In the two locally compiled series, startup took an extra 17–65 µs at the median. The million-iteration square sum took 7–11% longer and the repeating text case took 9–12% longer. The two square programs used 12–26 KiB more peak memory and occupied 1,504 more bytes each. Varying text ran 35–39% faster and the validated types workload ran 76–79% faster.

For a CPU-bound application, compare both backends using representative inputs. The developer CLI includes multiple runtime templates, the formatter dispatcher and editor support. The production CLI omits those templates and editor services. The existing [CI size and timing limits](performance.md#active-linux-x64-budgets) still apply to the production profile.

## Reproduce

Run the [offline check](../evidence/2026-12-15/preview5/verify.py) from the repository root to recalculate the comparisons and check the fixture hashes and sample counts.

```sh
python3 -B evidence/2026-12-15/preview5/verify.py
```

For fresh measurements use Linux x64, GNU time, Python, Git, Go and Rust 1.91.1. Rust is needed for the 0.1.4 baseline. Extract the Linux x64 developer CLI from 0.1.5 and the production CLI from 0.1.4 into separate directories under `target`. Make sure the checkout is clean.

```sh
python3 -B benchmarks/build/compare.py \
  --kscript target/dev/kscript --baseline target/previous/kscript \
  --fast --target x86_64-unknown-linux-musl --builds 5 --samples 30 >target/comparison.json
python3 -B benchmarks/build/compiler_rss.py \
  --kscript target/dev/kscript --samples 5 >target/compiler-memory.json
```
