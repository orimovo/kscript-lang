# Step 12 evaluation harness

[Plan step 12](../../plans/plan-index.md#reviewable-changes-in-dependency-order) · [Method](../../docs/performance.md) · [Evaluation protocol](../../docs/llm.md#prove-a-new-model-can-use-it) · [22 December results](../../evidence/2026-12-22/step-12/README.md) · [21 December baseline](../../evidence/2026-12-21/step-12-baseline/summary.md)

⚠️ No model has been run, so step 12 is still partial.

## Run

From a clean checkout, with Go and the Rust toolchain. Nothing is downloaded or installed.

```sh
cargo build --locked --release --no-default-features --bin kscript
cp target/release/kscript /tmp/kscript-prod
cargo build --locked --release --features host,mcp,fmt,lsp,debug,ide,fast-build --bin kscript
cp target/release/kscript /tmp/kscript-dev
(cd /path/kscript-libraries/services && cargo build --locked --release)
out=evidence/NEW
python3 -B benchmarks/evaluation/run.py --kscript-prod /tmp/kscript-prod --kscript-dev /tmp/kscript-dev \
  --catalogue /absolute/path/kscript-libraries-v1.json --target-dir target/matrix --rounds 3 \
  --docker-image debian:bookworm-slim --out "$out"
python3 -B benchmarks/evaluation/tracker.py --libraries /path/kscript-libraries --revision REVISION \
  --kscript /tmp/kscript-dev --provider /path/kscript-services --output "$out/tracker.json"
python3 -B benchmarks/evaluation/parallel.py --kscript /tmp/kscript-dev --output "$out/parallel.json"
python3 -B benchmarks/evaluation/tasks.py --validate --kscript /tmp/kscript-prod --output "$out/tasks.json"
python3 -B benchmarks/evaluation/ci.py RUN_ID --output "$out/ci.json"
```

Use the catalogue pinned in `catalogue.json` (`python3 -B tools/catalogue.py fetch --output DIR`), or record in the report how another one was made. `--docker-image` takes a local x86_64 image and never pulls.

| Part | Reuses | Measures |
| --- | --- | --- |
| Processes | [peers](../peers/run.py) and [agent](../agent.py) workloads | Verified launch median and p95 per round, Go, VM, standalone, PHP if installed |
| Application | [issue report](../application/run.py) | Checked loopback responses per round, median, p99, sampled RSS |
| Matrix | Release targets | CLI and app build and run per target, or why not |
| Tracker | [tracker.py](tracker.py) and the libraries' `issues_web.py` | End-to-end check, then signed-in page latency, form and component |
| Parallel | [parallel.py](parallel.py) | Four Redis reads in order and in a block, against a fake with a fixed delay |
| Tasks | [tasks.py](tasks.py) | Starter fails and reference passes, without a model |
| CI | [ci.py](ci.py) | Job results and budgets of one CI run, for platforms this host lacks |

## Coding tasks

```sh
python3 -B benchmarks/evaluation/tasks.py --kscript /tmp/kscript-prod --model NAME-AND-VERSION \
  --agent "your-agent {workspace}" --trials 5 --output trials.json
```

- `--condition quickstart` needs `--kscript /tmp/kscript-dev` and `KSCRIPT_CATALOG`: production builds have no `docs` command, so the run now stops at once.
- The command runs in a fresh directory holding `prompt.md`, the starter and, with `--condition quickstart`, `GUIDE.md`.
- A repair sees `feedback.txt`: compiler output, or that the behaviour is wrong. Never the hidden check.
- Every attempt is written out, failures included. An agent may add `metrics.json` (tokens, cost, calls).
- ⚠️ Go solutions run unsandboxed. Use a disposable machine.
- ⚠️ No model has been run. A paid model needs a spending cap and the owner's approval.

## Held-out tasks

A private set of five variants exists outside this repository (owner: the maintainer). Its digest is published with the [results](../../evidence/2026-12-22/step-12/README.md). Run it with `--tasks DIR`. ⚠️ They rename and renumber the public tasks, so they test memorised answers, not new kinds of work.

## Catalogue used by the baseline

Built locally with `tools/catalog.py` from kscript-libraries `764dbf1` (tag `catalog/356.1`) and a placeholder editor archive, not downloaded. Its digest is in `results.json` and differs from the pin.

## Limitations

| Area | Limit |
| --- | --- |
| Models | None run. It needs a paid account or a local model, and the owner's approval with a spending cap |
| Tasks | Public set is committed. The held-out set is close variants of it |
| Tasks | Five of the planned kinds only. No migration, validation form, version skew, permission-limited dependency or packaged queue job |
| Tasks | KScript and Go only. No PHP, Laravel or TypeScript equivalents. No full-tooling condition |
| Scores | No token, cost, invented-API or unsafe-action scoring |
| Peers | PHP and Laravel absent when not installed. No Node or database peer |
| Application | One host, loopback, no TLS. SQLite only in the tracker, no PostgreSQL. No peak RSS on macOS |
| Tracker | Sequential page reads with a Python client, so client time is included. No Go or PHP equivalent. Writes are checked, not timed |
| Parallel | A fake that waits a fixed time. No real Redis, network or `kscript-services` reads |
| Matrix | Only installed Rust targets. `build --target` works only on a Linux x64 host, so other hosts record a refusal. An emulated run is not a hardware result |
| Timing | One host, not dedicated. No allocation or build-time comparison |
