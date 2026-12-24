# KScript implementation plan through 1.0

[Delivery milestones](../docs/roadmap.md) · [Current language](../docs/language.md) · [Current libraries](https://github.com/orimovo/kscript-libraries/tree/main/libraries)

**Start with record correctness and typed functions.** Keep old projects running while adding concrete structs and behaviour contracts. Use one issue tracker to prove the language, packages and execution modes work together. The release target is a small CLI that can check a single script offline and ship the same code as part of a service.

This is the agreed design direction. The syntax, commands, package APIs and tests marked proposed are implementation targets. They are not a reference for the installed compiler. The [assessment evidence](#assessment-evidence), [baseline](plan-release.md#baseline-and-package-selection) and [reproductions](../SCRATCHPAD.md) document the starting point.

## Assessment evidence

The original assessment was a read-only review, with no versioned report to modify. Its scope was the [Rust main snapshot](https://github.com/orimovo/kscript-lang/tree/9faf20f), 661 commits beyond the local audit branch at `a80ab35`. The [records tests](https://github.com/orimovo/kscript-lang/blob/9faf20f/tests/records.rs), [composition rule](https://github.com/orimovo/kscript-lang/blob/9faf20f/src/compiler.rs#L1314-L1322) and [callback example](https://github.com/orimovo/kscript-lang/blob/9faf20f/docs/language.md#typed-function-types-proposed-not-implemented) explain why steps 01–03 come first. The [historical HTTP results](https://github.com/orimovo/kscript-lang/blob/9faf20f/docs/performance.md#http) use an older development build and a PHP CLI server. Repeat the application workload before drawing conclusions about current releases.

## Read by change

| Workstream | Start here | Result to demonstrate |
| --- | --- | --- |
| Compiler and standard values | [Language](plan-language.md) | Construct an Issue, pass a fake through a behavioural contract and catch a missing match case before execution |
| Developer experience | [Editor and agent tooling](plan-agent-tooling.md) | Discover the installed dialect, repair a typo and rerun one test offline |
| Application conventions | [Application structure and packages](plan-application.md) | Locate each route, policy, store, migration and job without a container or implicit globals |
| Server-rendered UI | [Views and actions](plan-web.md) | Render an escaped page and close an issue with or without browser scripting |
| Execution and hardware | [Runtime and measurements](plan-runtime.md) | Match sequential results and measure a real service under equivalent resource limits |
| Shared acceptance | [Integration tests](plan-integration.md) | Two submissions result in one update and one notification |
| Old KScript | [Old features against native](parity/README.md) | Every feature works natively, or says which decision it waits for |
| Distribution | [Release gates](plan-release.md) | Run the migration twice, promote a verified catalogue and restore the prior application |

## Reviewable changes in dependency order

Each row is a review boundary. Split compiler and library work into linked PRs and keep dependency upgrades separate. A stage is complete only when its observable result is recorded. The [release gates](plan-release.md) govern when a new spelling becomes the default.

| Order | Depends on | Change and owner | Exit evidence |
| --- | --- | --- | --- |
| 01 | Current main | Language maintainer records current constructor, projection, callback and dispatch behaviour. Library maintainer inventories exported records and generated models | Baseline fixtures and a list of affected packages, including the selected catalogue |
| 02 | 01 | Compiler fixes inherited defaults and introduces strict literal diagnostics under the existing record spelling | Imported float default survives. A misspelling fails at its key. Narrowing still drops private data |
| 03 | 01 | Compiler adds typed function values. Tooling exposes callback parameter and result types | A provider returning the wrong type fails checking. Dynamic callers receive a precise runtime error |
| 04 | 02 | Add dual record reader, explicit composition requirements and migration preview. Export the constructor of a composed type that has only composed defaults (importers get `KS_PRIVATE` today, owner-approved 19 December) | Both grammars work on the same graph. Reapplying a reviewed migration produces no edit |
| 05 | 03, 04 | Bind implicit behaviour contracts, generic record arguments and typed callback bounds | Real and fake stores satisfy the same interface. Incompatible signatures fail at their declarations or use sites |
| 06 | 04 | Add tagged enums, coverage checks and typed exception payloads in separate changes | Missing variants and malformed exceptions fail early. Fatal limits remain fatal |
| 06a-codec | 06 | DONE (21 December): explicit `Enum.decode(any)`, a constructed mark that every implicit check requires, and typed bodies that decode nested enums. No opcode, rule field or image change ([rules](../docs/language.md#variants-come-from-construction-or-decode)) | A forged `{"#tag": ...}` from JSON, `any`, a field, a list, an optional, an `any` match subject, a built map, a re-tag or a merge copy fails `KS_TYPE` on the VM and standalone (`cargo test --locked --test it tagged_enums::`). The gate is closed for auth or permission use of an enum after an independent review of this change |
| 06b-coverage | 06 | DONE (21 December): exhaustive `match` over string-backed and tagged enums, `KS_MATCH` for a missing variant or uncovered null, `KS_UNREACHABLE` for repeated arms and a `_` after full coverage, quick fix and arm completion ([rules](../docs/language.md#a-match-covers-every-variant)). No opcode or image change. | Adding a variant fails every match that omits it, with the arms to add listed (`cargo test --locked --all-features --test it match_coverage::`) |
| 06c-errors | 06 | DONE (21 December): `error Name { field: Type }`, `throw Name "message" { field: value }`, typed `catch Name as e` (also `alias.Name`) with a checked payload, forged same-name maps fatal at the handler, `Type` and `Validation` reserved. No opcode or image change ([rules](../docs/language.md#typed-payloads)). Step 06 is complete | A bad field fails at the throw, a handler reads the refined `id`, an unrelated error propagates and cleanup runs once on rethrow (`cargo test --locked --test it typed_errors::`) |
| 07 | 01, then each syntax change | Extend offline discovery, diagnostics, formatter, IDE, MCP and docs in step with the compiler | One source of signatures and effects. Old installations never suggest unsupported syntax |
| 08 | 01 | Libraries build a plain form, scoped store and outbox with current syntax. Start release compatibility checks for typed views | An authorised edit works without scripts. A denied edit has no effects |
| 09 | 04–08 | Libraries migrate model, job and view contracts. Compiler checks explicit component actions. Bind the typed result to the form adapter | Old forms and new components pass the same HTTP tests. DONE (22 December). 21 December: `action name(..)` in components, `Name.apply` and typed component views ([rules](../docs/language.md#component-actions)); the issue tracker runs one set of HTTP tests on both ([libraries](https://github.com/orimovo/kscript-libraries)). 22 December: a declared component runs through the library's `open`, `saved`, `refresh` and `reply`, and the counters run one set of HTTP tests on both kinds. Also `<form on:submit={name}>`, per-input failures, `int` form inputs, `bind`, `on:click` and `computed` ([rules](../docs/language.md#bound-inputs-clicks-and-computed-values)). Exported components ([rules](../docs/language.md#components-in-other-files)). The issue tracker uses a store contract and a typed job. A missing job field is a compile error ([rules](../docs/language.md#query-fields)) |
| 10 | 09 | Add the optional client module and starter preset | Loading, focus, retry and conflict cases pass with scripts on and off. DONE (22 December), waiting for a release and a catalogue tag. The client is a file in `kscript/component` and the preset is `kscript make app DIR --issues` ([generator](../docs/scaffolding.md#the-issue-tracker), [web](plan-web.md#the-optional-client)). No compiler change. Not built: optimistic changes and previews while typing |
| 11 | 01, 03 | Runtime builds a sequential reference, bounded joins and versioned IR experiments | Backend parity, verified limits, denied effects and cancellation cleanup. DONE (22 December): `parallel { }` runs in order on every backend and starts its reads together in `host` builds ([runtime](plan-runtime.md#1-join-independent-expressions-within-one-scope)). Joining calculations stays experimental behind `parallel-exec`, which no released build enables |
| 12 | 08–11 | Run application benchmarks, architecture matrix and held-out coding tasks | Reproducible evidence, limitations and unsuccessful trials published together. DONE (22 December): [results, unsuccessful trials and limitations](../evidence/2026-12-22/step-12/README.md) from the [harness](../benchmarks/evaluation/README.md). One model attempt per task; no timing on Windows, arm64 or real Linux hardware |
| 13 | All required gates, including 14–19 and 28 | Release maintainers freeze grammar, publish the supported matrix and rehearse upgrades | Independent reviews complete, rollback proven, no unresolved mandatory failures |

| 14 | 04 | Field visibility and inline rules on structs, then every-field error reports ([language 10](plan-language.md#10-fields-rules-and-visibility)) | Input cannot set a private field |
| 15 | 14, 06 | Derived fields, nested variants and unions ([language 11](plan-language.md#11-variations-of-a-struct)) | A variant cannot drop a field. DONE (22 December). `from` and nested structs ([rules](../docs/language.md#derived-fields-and-nested-structs)). Part 2, first slice (21 December): literal fields, defaults and a free `?` on derived fields, `private set` derived across files. Unions (22 December): `type A = B \| C`, matched by struct ([rules](../docs/language.md#unions-of-structs)). `toJson(Type, extra)` ([rules](../docs/language.md#write-a-value-as-another-struct)) and `Outer.` in the editor |
| 16 | 14 | `json Name for Type` and unknown-key options ([language 12](plan-language.md#12-json-in-and-out)) | A mapping round trips and two bad fields give two errors. DONE (21 December): both, and `strict` and `...field` for unknown keys ([rules](../docs/language.md#json-mappings)). Not built: a mapped typed body (422), mapped lists, `JsonSerialisable` and the tagged enum wire tag |
| 17 | 03 | Typed route literals and guards on any function ([web](plan-web.md#typed-route-literals)). Needed before 09 | A route and a direct call refuse the same user. DONE (21 December): `->can` on functions ([rules](../docs/language.md#guards-on-functions)), typed route literals, guard lists and editor support inside the literal ([rules](../docs/language.md#typed-route-literals)) |
| 18 | 03, 17 | Library add-ons with declared targets ([web](plan-web.md#library-add-ons)) | A wrong target fails at the `->`. DONE (22 December). Targets are checked, and an add-on with a body runs around the function through `next()` ([rules](../docs/language.md#add-ons)). Constant arguments (18c), `call.key` and `slot` (18d), listings (18e). Add-ons on methods and `->alias.name()` are out of scope until decided |
| 19 | 14, 17 | Typed models, relations and account defaults ([application](plan-application.md#models-ids-and-accounts)) | An unexposed model cannot be returned. DONE (22 December): typed rows, `where`/`findBy`, polymorphic ids and bounded relation loads ([rules](../docs/language.md)). The pinned library catalogue is still to be raised |
| 20 | Current main | Library maintainer adds Ed25519 verify, sign and keygen ([application](plan-application.md#relay-crypto-and-step-up-sign-in)) | A changed byte, key or signature is refused |
| 21 | Current main | Library maintainer adds step-up sign-in with `auth_time` ([application](plan-application.md#relay-crypto-and-step-up-sign-in)) | A stale or missing `auth_time` fails the callback |
| 22 | Current main | Runtime adds server WebSocket routes and a `kscript/socket` library ([runtime](plan-runtime.md#5-server-sockets)) | No valid headers, no upgrade. One socket is sent to and closed |
| 23 | 22 | Socket timers and test client ([runtime](plan-runtime.md#5-server-sockets)) | A 5 minute idle close passes without waiting |
| 25 | 20–23, a release and catalogue tag | Libraries run a relay fixture ([integration](plan-integration.md#relay-fixture)) | Every relay case passes on the released CLI |
| 26 | 22, 23 | Compiler adds a `bytes` type, runtime adds binary messages ([runtime](plan-runtime.md#6-bytes-and-binary-messages)) | 32 KiB of any byte values arrives unchanged |
| 27 | 14, 16 | Declarative cross-field rules on structs, no function calls or database queries ([language 12](plan-language.md#cross-field-rules)) | A two-field rule fails with the other field errors. DONE (21 December): [rules](../docs/language.md#cross-field-rules) |
| 28 | 05, 06 | Methods on enums, then generic enums, in separate changes ([language 9](plan-language.md#methods-and-generics-on-enums)). Owner-approved 24 December | `Outcome<int>` refuses a text payload, a method call is checked like a struct method and a forged map still fails `KS_TYPE` |

Steps 20–26 serve the runner-warden-cloud relay, which waits for 20–23 and 25 (owner, 20 December). Step 24 (held requests for long-poll) is withdrawn and its number is not reused: the relay's key check answers 204 at once and the machine polls again every 2 s (relay owner, 20 December). Step 26 follows and blocks neither. They need none of 03–19 and can run beside them. 22 and 23 change the host, so coordinate with 11. Each step extends discovery and docs as 07 requires. Typed route literals (17) apply to socket paths when both exist. They ship in ordinary releases and do not wait for 13.

The hardware experiments can proceed independently. WASI, RISC-V and accelerator prototypes do not block 1.0 unless promoted into the supported matrix.

## Syntax decisions

Keep `type` for single-value rules, `struct` for concrete data and methods, `interface` for behaviour, `fn` for executable code and `enum` for finite alternatives including payloads. Composition declares its dependencies. Avoid class inheritance, interchangeable record spellings after migration, magic property queries and automatic remote exposure.

Proposed example for the first compiler and tooling changes:

```text
type Quantity with [int] { min: 1 }

struct Invoice {
    amount: money
    quantity: Quantity = 1
    fn total(): money => this.amount * this.quantity
}

interface PaymentProvider {
    fn charge(amount: money): string
}

fn checkout(provider: PaymentProvider, invoice: Invoice): string =>
    provider->charge(invoice->total())

let invoice = Invoice(amount: GBP12.50, quantity: 2)
echo invoice->total()
```

Expect `GBP25.00`. Reject zero quantity, a provider accepting a different type and a result other than string. Use a tagged result instead of string when consumers need to distinguish declines from pending charges. Keep payment transport and credentials out of the fixture.

## Approved features folded into this plan

Sections 10–13 of the [language plan](plan-language.md), the route, guard, add-on and view rules in the [web plan](plan-web.md) and the model rules in the [application plan](plan-application.md) were approved by the owner on 18–19 December. Where an earlier sketch used another spelling, this plan's grammar wins:

| Earlier sketch | In this plan |
| --- | --- |
| `type User { ... }` or a body `interface` | `struct` |
| `extends [A]` | `with [A]` |
| `router.get("/:id", "show")` | `router.get(/:id<int>, show)` |

Already on main, so do not rebuild: `<k:>` tags, hidden fields, named imports, null safety, dropping undeclared keys, `export { }` lists and both view forms. For the release each reached, check the files under `progress/` and [earlier progress](../PROGRESS.md).

Still open, so prototype before deciding:

- Whether an unguarded write or model route warns, with `->public()` to silence it.
- How a plain function call gets `me` outside a web request.
- `export routes`, `serve`, `redirect` and policies that take `me` in place of the request context.

## First implementation session

1. Start at the current language main with a separate worktree for library changes. Recheck [catalogue.json](../catalogue.json), find consumers of composed defaults and save the selected CLI and package versions.
2. Add the failing Price and Item case from the scratch pad to [records.rs](../tests/records.rs). Add an imported declaration, an explicitly supplied rate and an invalid override. Preserve the existing integer-default case.
3. Resolve defaults in the defining module, then run the following focused checks from the language root. Proceed to literal diagnostics as a separate change. Never fix a regression by weakening projection, loosening grants or disabling a required fixture.

```sh
cargo test --locked --test it -- records:: declared_fields:: methods::
python3 -B tools/check.py
```

4. Run the [full Rust checks](../docs/status.md#checks) for frontend changes. Include exact spans, editor corrections, examples, VM and standalone results, catalogue compatibility and independent security review. Update the owning chapter and [progress](../PROGRESS.md) as each behaviour becomes available.
