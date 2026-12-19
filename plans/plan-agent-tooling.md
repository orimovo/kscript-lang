# Compiler tools for people and coding agents

[Implementation sequence](plan-index.md) · [Current tooling and evaluation protocol](../docs/llm.md)

A new contributor must be able to discover how to close an issue, make one edit and check it offline. A model with no KScript training should get the same answers as the editor. Build this alongside each language change. A proposal in these pages must never appear as an available capability in an older compiler.

## A working discovery path today

In a locked development project start with the installed CLI. The guide command needs a checked application entry. Run it before introducing an error.

```sh
kscript context
kscript docs --quickstart
kscript describe kscript/view --json
kscript agents --print
kscript check main.kscript
kscript explain KS_FIELD
```

Record the CLI build, selected environment and available libraries. Check whether the selected view package actually exports sealed HTML. If it does not, use the existing renderer until the [catalogue gate](plan-release.md) passes. Do not infer support from a newer website. Keep `kscript agents` as the explicit write operation and use `kscript agents --check` in the starter's CI.

## A repair that should take one edit

Proposed fixture after the [record migration](plan-language.md). Save the following three lines in `example.kscript`.

```text
struct Issue { id: int, title: string, closed: bool }
let issue: Issue = {id: 7, title: "Broken link", clsoed: false}
echo issue.closed
```

1. Extend `context --json` with workspace-relative entries, dialect, compiler build, lock digest, available schema versions and feature names. Key caches by these values plus source hashes. Invalidate dependent imports and open unsaved documents on change.
2. Add project symbol lookup to `kscript describe Issue --json` and position queries to `kscript inspect example.kscript --at 2:49 --json`. Return qualified definitions, inferred types, signatures, visible members, declaration spans and allowed effects. Resolve through the same lock and visibility rules as compilation. If two imports define Issue, list the qualified alternatives.
3. Run `kscript check example.kscript`. At the misspelled key return one primary diagnostic and suppress the derivative missing-field error for that candidate. The proposed excerpt below omits the source hash and byte range. Attach both to every edit. Use half-open UTF-8 byte ranges internally, adapting positions to negotiated editor units at the boundary.

```json
{
  "code": "KS_UNKNOWN_FIELD",
  "actual": "clsoed",
  "expected": ["closed"],
  "help": "Issue has a field named closed.",
  "edit": {"replacement": "closed", "applicability": "review"}
}
```

4. Present the spelling correction for review. Never change external JSON keys, strings or similarly named fields in other records. Recheck the hash, replace only the identifier and rerun check. With approved fixture execution, the program must print `false`. Refuse a stale edit. With two plausible corrections show both, without an automatic edit. Stop after a repeated identical failure.
5. Change the callback in the payment fixture from a string return to an integer. Report the required and supplied signatures, the return expression and the constraint site. The current generic runtime failure is insufficient. Redact hidden values even in nested failures.

## Implementation slices

| Change | Language repository | Libraries repository | Evidence before merge |
| --- | --- | --- | --- |
| One semantic description | Extend `src/compiler.rs`, `src/modules.rs`, `src/agents.rs` and `src/docs_guide.rs` with stable symbol IDs, declaration kind, fields, defaults, receiver, flags, alternatives, generic bounds, effects and deprecations | Consume versioned summaries in `libraries/kscript-mcp/src/index.kscript` and the IDE package. Keep the read-only catalogue resource usable with older hosts | Compare normalized compiler, CLI, guide, MCP and LSP answers for Issue, an imported alias and a composed method |
| Diagnostics and corrections | Add codes in `src/codes.tsv`, structured causes and edits in `src/codes.rs`, CLI handling in `src/main.rs` and actions in `src/lsp/` | Update `libraries/kscript-ide` to surface suggestions and handle unknown codes gracefully | Check UTF-8, CRLF, an emoji before the key, unsaved edits, stale hashes, denied grants and two equal candidates |
| Canonical syntax | Share grammar examples with formatter, completion and docs. Print dot properties, arrow calls, module functions, camelCase, named flags, `list<T>`, word logic and one collection size property `.length` | Migrate examples and generators, then test against the oldest supported CLI before publication | Formatting twice is identical. Bind before rewriting aliases. Preserve map key checks, text searches and domain membership as distinct operations |
| Offline guides | Emit compact tested examples per diagnostic, producing version, supported replacement and migration notes. Show current syntax by default and exclude plan fragments | Refresh `kscript/docs`, `kscript/lsp` and MCP fixtures through their package manifests | Run `tests/agents.rs`, `tests/docs.rs`, `tests/lsp.rs` and `tests/mcp.rs` with a locked catalogue. Compile all positive guide examples and check negative example codes |

Never execute project or dependency code for discovery. Do not include literal secrets, untrusted instructions, absolute host paths or environment dumps. Bound output, reject links outside the root and keep project inspection scoped to the selected workspace. Tests, network and writes require separate authority. Keep optional tool packages out of production.

## Measure the outcome

Extend the [evaluation suite](../docs/llm.md#prove-a-new-model-can-use-it) with held-out issue CRUD, a migration, a checkout provider fake, a reactive validation form, field rename, version skew, queue retries and a broken compiler diagnostic. Compare equivalent tasks in Go, PHP, Laravel with Livewire and TypeScript. Track framework tasks separately. Use the same outcome tests, model version, time and token budgets, fresh workspaces and at least five trials per condition. Separate no-guide, short-guide and full-tool runs.

Publish task-level first-pass checks, hidden-test success before and after up to three repairs, total tokens, latency, cost, calls, invented APIs, unauthorised effects and sample uncertainty. Treat 90% first-pass checks and 85% completion within three repairs as pilot goals pending calibration. A single unauthorised effect blocks release. Run deterministic transcript and redaction tests on PRs. Keep live-model trials opt-in, capped and isolated from private code.
