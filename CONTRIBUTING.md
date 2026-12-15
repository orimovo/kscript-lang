# Contributing to KScript

Read [the project guidance](AGENTS.md), [delivery plan](docs/roadmap.md) and [current progress](PROGRESS.md) before making changes. Follow the [quality gates](docs/ci-cd.md) and use [development checks](docs/status.md) for the area you change.

## Adding a performance suggestion

Use [SUGGESTIONS.md](SUGGESTIONS.md) to record a specific experiment another contributor or coding agent can evaluate. Check for an existing entry first. Extend the same entry when a result changes. Keep the [implementation status table](SUGGESTIONS.md#implementation-status) and its count in sync. Link adopted changes to implementation, tests and evidence. Keep earlier findings and explain any contradiction. A suggestion does not authorise a language change or override the design and security rules.

### Required entry structure

Copy this template for each new entry. Keep all fields. For an unmeasured proposal, say **unmeasured**, state what prompted it, and give the smallest test that could disprove it. For a measurement made elsewhere, name the original implementation and identify what remains untested here.

```markdown
## Short action and affected operation

**Status and scope** — Proposed, measured, adopted, rejected or superseded.
Give the date, milestone, affected backends and exact baseline revision.

**Problem** — Give a minimal input, the observable cost or failure, and
links to the current code and owning design chapter.

**Change and hypothesis** — Describe one reversible change, why it might
help, the expected metric and what must remain unchanged.

**Evidence** — Link the baseline and trial source or patch, workload,
raw observations and analysis. State whether the result is local or
transferred from another implementation.

**Reproduction** — List prerequisites, platform, versions, flags,
commands, data, warm-up, concurrency, sample count and ordering.
Identify which setup and compilation costs are included.

**Results and limits** — Give units, baseline and candidate measurements,
spread, relative change, errors, regressions and confounders.
For an unmeasured proposal, describe the data still needed.

**Decision and next test** — State what would justify adoption or rejection,
which regression cases must pass and which platforms still need testing.
```

### Evidence rules

- Put small, reviewable files under `evidence/YYYY-MM-DD/` with descriptive names. Link them from the entry. For large captures, link an immutable artifact and give its digest. Provide a portable input or generator, a patch or revision and an analysis command. A private path, dashboard screenshot or percentage alone is insufficient.
- Follow the [measurement protocol](docs/performance.md). Compare the same inputs and observable work on the same host. Separate build time, startup, warm VM, native and server results. State whether a percentage compares medians or is the median of paired changes. Identify the direction of improvement.
- Include raw samples, units, failed runs and reasons for exclusions. Verify output, errors, resource limits and side effects before scoring speed. For servers also record load shape, SQL counts where relevant, tail latency, CPU and memory. Record missing data explicitly.
- Keep credentials, personal data, private host details and executable binaries out of the evidence. Use synthetic data. Review scripts and patches before running them. Preserve existing authorization, isolation and resource bounds.
- Update [PROGRESS.md](PROGRESS.md) when verified evidence changes project status. Mark exploratory findings separately from shipped changes. The [interpolation evidence](evidence/2026-12-15/README.md) demonstrates a replayable trial and a separate analysis of external measurements.

### Before submitting

Run `python3 -B tools/check.py` and `git diff --check`. Verify links in new Markdown files and run the evidence analysis from a fresh checkout. Include the commands and any skipped checks in the change description. For runtime changes, also run the relevant Rust and compatibility tests from [development status](docs/status.md).
