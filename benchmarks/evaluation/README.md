# Step 12 evaluation harness

[Plan step 12](../../plans/plan-index.md#reviewable-changes-in-dependency-order) · [Method](../../docs/performance.md) · [Evaluation protocol](../../docs/llm.md#prove-a-new-model-can-use-it) · [Baseline](../../evidence/2026-12-21/step-12-baseline/summary.md)

⚠️ Steps 09 and 10 are not finished. Everything recorded so far is a **baseline**, not the step 12 result.

## Run

From a clean checkout, with Go and the Rust toolchain. Nothing is downloaded or installed.

```sh
cargo build --locked --release --no-default-features --bin kscript
cp target/release/kscript /tmp/kscript-prod
cargo build --locked --release --features host,mcp,fmt,lsp,debug,ide,fast-build --bin kscript
cp target/release/kscript /tmp/kscript-dev
python3 -B benchmarks/evaluation/run.py --kscript-prod /tmp/kscript-prod --kscript-dev /tmp/kscript-dev \
  --catalogue /absolute/path/kscript-libraries-v1.json --target-dir target/matrix --out evidence/NEW
python3 -B benchmarks/evaluation/tasks.py --validate --kscript /tmp/kscript-prod --output evidence/NEW/tasks.json
```

Use the catalogue pinned in `catalogue.json` (`python3 -B tools/catalogue.py fetch --output DIR`), or record in the report how another one was made.

| Part | Reuses | Measures |
| --- | --- | --- |
| Processes | [peers](../peers/run.py) and [agent](../agent.py) workloads | Verified launch median and p95, Go, VM, standalone, PHP if installed |
| Application | [issue report](../application/run.py) | Checked loopback responses, req/s, median, p95, p99, sampled RSS |
| Matrix | Release targets | CLI and app build and run per target, or why not |
| Tasks | [tasks.py](tasks.py) | Starter fails and reference passes, without a model |

## Coding tasks

```sh
python3 -B benchmarks/evaluation/tasks.py --kscript /tmp/kscript-prod --model NAME-AND-VERSION \
  --agent "your-agent {workspace}" --trials 5 --output trials.json
```

- The command runs in a fresh directory holding `prompt.md`, the starter and, with `--condition quickstart`, `GUIDE.md`.
- A repair sees `feedback.txt`: compiler output, or that the behaviour is wrong. Never the hidden check.
- Every attempt is written out, failures included. An agent may add `metrics.json` (tokens, cost, calls).
- ⚠️ Go solutions run unsandboxed. Use a disposable machine.
- ⚠️ No model has been run. A paid model needs a spending cap and the owner's approval.

## Catalogue used by the baseline

Built locally with `tools/catalog.py` from kscript-libraries `764dbf1` (tag `catalog/356.1`) and a placeholder editor archive, not downloaded. Its digest is in `results.json` and differs from the pin.

## Limitations

| Area | Limit |
| --- | --- |
| Tasks | Committed, so a **public practice set**, not held out. Put private variants elsewhere and pass `--tasks DIR` |
| Tasks | Five of the planned kinds only. No migration, validation form, version skew, permission-limited dependency or packaged queue job |
| Tasks | KScript and Go only. No PHP, Laravel or TypeScript equivalents. No full-tooling condition |
| Scores | No token, cost, invented-API or unsafe-action scoring |
| Peers | PHP and Laravel absent when not installed. No Node or database workload |
| Application | One process, loopback, no TLS or database. No peak RSS on macOS |
| Matrix | Only installed Rust targets. Cross builds are not run. `build --target` works only on a Linux x64 host, so other hosts record a refusal |
| Timing | One host, not dedicated. No allocation, build-time comparison or interleaved rounds across revisions |
