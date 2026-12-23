# Migration and release gates

[Implementation sequence](plan-index.md) · [Integration tests](plan-integration.md) · [Current release procedure](../docs/ci-cd.md#cut-a-release)

Treat these as evidence gates, with no release date implied. Ship small increments. A language PR can add compatible support before a package uses it. Keep dependency upgrades separate from behavioural changes. The existing gated workflows own publication.

## Baseline and package selection

At the planning snapshot, language main `9faf20f` reports 0.7.0. The [catalogue selection](../catalogue.json) is:

```json
{
  "tag": "catalog/297.1",
  "sha256": "b0b30490ae95338c4d6017590fc811ec0045290f014200c96cfc39c8f748d176"
}
```

This is a historical observation. Always read the current file before starting. The reviewed libraries main tree `d451700` adds sealed HTML and escaping helpers beyond that tag. A source revision identifies an inspection, never a package selection. Do not copy the historical pin into a newer branch.

Use [compatibility.yml](../.github/workflows/compatibility.yml) to test the pinned catalogue, newest released catalogue and catalogue built from libraries main. Use [compatibility-publish.yml](../.github/workflows/compatibility-publish.yml) for the promotion PR. Select only a released `catalog/*` tag and its verified SHA-256. Never lower the pin or substitute a library commit or action. A missing helper must disable the new path or give an actionable diagnostic. Never fall back to unchecked HTML.

## Record baseline (step 01)

Taken 19 December at main `7a07097` with compiler 0.7.0 and `catalog/297.1`. The `baseline_*` cases in [records tests](../tests/records.rs) hold the constructor, projection, callback and dispatch behaviour. A later step that changes one of them changes its assertion there.

| Behaviour | Baseline |
| --- | --- |
| Composed literal default (`int`, `string`, `bool`, `null`) | Kept |
| Composed float, negative, constant or enum default | Dropped, so the argument became required (`KS_MISSING`). Fixed in step 02 |
| Unknown constructor label | `KS_LABEL` |
| Source literal omitting a field that has a default | `KS_FIELD` |
| Unknown key in a source literal, narrowed value or parsed JSON | Silently dropped. Source literals are `KS_FIELD` since step 02 |
| `function` parameter | Result unchecked. Arity fails at run time (`KS_ARGUMENT`) |
| Method call | Chosen from the declared type, not the type that built the value |

Inventory of the `catalog/297.1` tree, `libraries/` and `providers/`, with its examples and tests:

| Item | Result |
| --- | --- |
| Record declarations | 143 in 67 files, 135 exported |
| Records composed with `with [...]` | None, so no catalogue package consumes a composed default |
| Records declaring a field default | None. Constructors rely on optional fields |
| Generated models | Block-declared records from builder libraries such as `orm`, `job`, `mail` and `live` ([queries](../src/compiler/queries.rs)). They compose nothing |
| Packages affected by the composed default fix | None |
| Consumers affected by strict literals | One: `tests/view_render.py` on libraries main passes a `note` key in a `Book` literal. Remove it before the ecosystem job runs a compiler with step 02 |

In this repository only [the invoice starter](../src/starters/api/invoice.kscript) exports a record, without defaults or composition.

## Order of changes

| Stage | Prerequisite and change | Promotion evidence | Recovery if it fails |
| --- | --- | --- | --- |
| Baseline | Capture current CLI, selected packages, existing locks and output fixtures | Reproduce known divergences and prove clean offline restore | Retain current CLI and lock. Fix fixture provenance first |
| Compatible compiler | Add default fix, strict literal errors (owner-approved 19 December, no warning-only stage), struct reader and typed function signatures with old record support | Current applications check, old catalogue still loads, compiler and editor agree, new negative fixtures fail as intended | Keep previous release. Disable proposed grammar in generated examples |
| Tooling and contracts | Add migration preview and behavioural contracts after the dual reader. Carry declarations through editor, descriptions and execution | Migrate a copy of the starter twice. Second pass has no changes. Fake and real providers pass identical contract tests | Discard migrated copy. Keep existing grammar supported |
| Libraries | After a supporting compiler ships, update package manifests and public contracts, regenerate package examples and test the oldest supported compiler | VM and standalone, app locks, denied grants and test-only imports checked. Existing users retain a compatible line | Hold package release. Preserve compatible package versions |
| Catalogue and apps | Publish via gated library release, verify digest, raise the language selection through compatibility PR, review regenerated application locks | All three catalogue lanes assessed, required gates green, sealed HTML and generated actions exercised in the sample app | Block promotion or publish a forward correction. Restore the previous complete app bundle and its runtime together |
| Runtime and enhanced UI | Start from passing sequential and no-script cases. Enable each optimisation independently | Matching results, benchmark evidence, browser checks, memory and size budgets, no regression in isolation | Select sequential or manual form adapter. Keep previous supported runtime and image pair |
| Stable grammar | After supported packages and starters migrate, remove transitional concrete interface syntax in an announced breaking release | No ambiguous declaration left, migration guide tested, signed archives and restore rehearsal on each supported platform | Delay removal. Keep compatibility diagnostics in the editor |

## Concrete migration procedure

1. Inventory declarations by parsed kind, public export, generated model, interface composition, callback and use site. Record baseline behaviour with current tests and review the dependency graph. Produce a proposed `kscript migrate --dry-run` report of edits, blocked sites and package prerequisites. Do not run dependency hooks.
2. First add `struct` as an alternative reader for concrete records. Keep existing `interface` records valid during the transition. Require bodyless methods for the new behavioural form. Reject mixed contracts. Keep empty legacy records unambiguous by requiring manual migration before the old syntax is retired. Emit a dedicated diagnostic pointing to `struct` thereafter.
3. Offer a proposed `kscript migrate --apply` on reviewed, hash-matched source files. Rewrite only resolved concrete declaration tokens. Preserve identifiers, comments, text literals, import aliases, external JSON keys, database columns and public wire names. Require review for dynamic callables, projected literals, helper exposure and inferred defaults. Never infer a remote action from a method's visibility.
4. Migrate packages from leaves toward dependants. Record the minimum supported compiler in release metadata. If the current resolver cannot enforce that floor, keep shared packages on the older syntax until enforcement lands. Report incompatible versions before compiling. Bump a tagged manifest before editing a published package. Run `python3 -B tools/releases.py` after committing library changes, following the library repository's instructions.
5. Review `kscript.lock` and development lock changes separately. Prevent new grants, changed providers or new network access from being accepted automatically. Rebuild offline with the reviewed selection, rerun the [full application](plan-integration.md), then compare public payloads and database state.
6. For database changes add compatible columns and outbox tables first, backfill and verify counts before switching writes. Drain or version old jobs and preserve deduplication keys. Rehearse downgrade with pending messages. Postpone destructive cleanup until the rollback window closes.

## Website switch-over checks

Run these on staging before `kscript.orimovo.co.uk` moves from the C# site to the native one. A failed check holds the switch. The [site workflow](../.github/workflows/docs.yml) has no deployment target yet, so add the staging one first.

| Area | Passes when |
| --- | --- |
| Old downloads | Every published `/v/<version>/` file, its `SHA256SUMS`, `/v/latest/` and `/v/index.json` answer with the same bytes as on the C# site |
| Release history | `/releases` lists the releases from both repositories. Today the native builder reads only `kscript-lang` releases |
| Versioned docs | Each `/docs/<version>/` and `/docs/versions.json` still answer |
| Links | Internal links and the addresses the C# site served resolve, directly or by redirect. A missing page returns 404 |
| Translations | Every published language renders, and the language cookie redirects as before |
| Interactive features | Everything that runs in the browser works, checked in a real browser |
| Load | A mixed load on the home, releases, downloads and benchmarks pages answers every request, and the pages still answer afterwards |
| Rollback | The previous C# deployment can be restored, and has been restored once on staging |

The load check reads real pages and their content. A health route alone can answer while every page fails.

## Ready for 1.0

Publish a normative grammar, typing and evaluation rules, effect and failure semantics, platform exceptions and a conformance corpus. Version source compatibility, public library APIs, tool JSON, host ABI and executable image formats separately. Define the supported reader/writer pairs and the deprecation window before removing any alias. Require release notes with before/after examples, automated fixes where safe and an explicit list of manual decisions.

Run the [current CI and release checks](../docs/ci-cd.md), including optimised native cases, installer integrity, production omission, developer and CI profiles, archive verification and offline rollback. Recheck every supported OS and architecture. Require an independent security review for compiler, grants, package trust, host, installer, authentication, ownership and deployment changes. Track open findings in the scratch pad until covered. Record measured performance, model trial conditions and unsupported targets. Publish only when every mandatory gate has evidence.
