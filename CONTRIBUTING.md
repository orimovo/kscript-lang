# Contributing to KScript

Read [AGENTS.md](AGENTS.md), the [roadmap](docs/roadmap.md) and current progress (the newest files under `progress/`, then [earlier history](PROGRESS.md)) first. Each fact has one owning chapter. Change that chapter and link to it elsewhere.

## Workflow

| Step | Rule |
| --- | --- |
| Scope | Name the milestone, rule and acceptance case. Keep the change small enough to verify against it |
| Branch | `feat/…`, `fix/…`, `docs/…` or `chore/…` |
| Tests | Add a failing regression for each defect. Language changes cover valid and invalid input, spans, editor suggestions and an executable example |
| Checks | `python3 -B tools/check.py`, the [Rust checks](docs/status.md) for compiler changes, `git diff --check` |
| Review | Compiler, permission, resolver, installer and host-service changes get an independent [security review](AGENTS.md#security-review) |
| Notes | Record each verified change in its own `progress/YYYY-MM-DD-short-slug.md` and open cross-cutting findings in [SCRATCHPAD.md](SCRATCHPAD.md). Close a finding with its regression test |
| Docs | State the current behaviour only. No history, no duplicated explanations. In GitHub Markdown write ≈ for "approximately", never a bare `~` pair |

## Performance suggestions

Record an experiment in [SUGGESTIONS.md](SUGGESTIONS.md). Extend an existing entry when its result changes, and keep the [status table](SUGGESTIONS.md#implementation-status) and count in sync. An **Implemented** row links code or tests plus a benchmark or evidence file.

Each entry has these fields. For an unmeasured idea say **unmeasured** and give the smallest test that could disprove it.

| Field | Content |
| --- | --- |
| Status and scope | Proposed, in progress, implemented, rejected or superseded. Date, milestone, backends, baseline revision |
| Problem | Minimal input, observable cost, links to the code and owning chapter |
| Change and hypothesis | One reversible change, expected metric, what must stay unchanged |
| Evidence and reproduction | Raw samples, commands, versions, warm-up, sample count and ordering. Say what setup cost is included |
| Results and limits | Units, spread, relative change, errors and confounders |
| Decision | What justifies adoption or rejection, and which platforms remain untested |

Evidence rules:

- Follow the [measurement protocol](docs/performance.md). Compare identical inputs and observable work on one host. State whether a percentage compares medians or is the median of paired changes.
- Keep small files under `evidence/YYYY-MM-DD/` and index them in the [evidence README](evidence/README.md). Link large captures by immutable artifact and digest.
- Verify output, errors and resource limits before scoring speed. Record failed runs and exclusions.
- Use synthetic data. Keep credentials, private host details and binaries out of evidence.
