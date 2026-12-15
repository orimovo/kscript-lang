# Delivery and migration

[Plan](../README.md) · [CI/CD](ci-cd.md) · [Packages](packages.md) · [LLM tooling](llm.md)

## Delivery order

Each milestone ends in runnable evidence. Keep the existing KScript project supported while exploring the new engine. Milestones are dependencies, without calendar estimates.

| Milestone | Work | Exit evidence |
| --- | --- | --- |
| 0 · Establish the baseline | Pin a reference revision, catalogue language features and packages, define the threat model and implement the initial CI runner. | Clean checkout reproduces reference fixtures. A deliberately failing test blocks merge. Record platform gaps and benchmark versions. |
| 1 · Define the language | Grammar, formatter, binding, native descriptors, versioned diagnostics, editor and offline agent discovery. | One source generates matching docs, type hints, CLI and MCP answers. Positive and negative cases cover ambiguous syntax. |
| 2 · Run a vertical slice | Typed IR, bytecode, native prototype, minimal library and checked file broker. | Execute the copy example below through both paths. Compare with C# behaviour where applicable. Review performance and decide whether to proceed with LLVM. |
| 3 · Secure extensibility | Resolver, manifests, policy, signed artifacts, scoped extensions and isolated providers. | Four package migrations, denied undeclared effects, reproducible offline restore and revocation drill. |
| 4 · Complete the runtime | Collections, error model, memory management, concurrency, I/O, networking and cross-platform builds. | Backend parity, stress and memory budgets, per-platform artifact smoke tests and documented limits. |
| 5 · Ship application workflows | HTTP, data, authentication, jobs, live components, desktop and developer tooling. | Reference issue tracker passes end-to-end, migration, security, accessibility and LLM tasks. |
| 6 · Preview and stabilise | Upgrade tooling, performance comparisons, documentation, security review and release rehearsals. | Signed preview, rollback proof, compatibility report, no unresolved release blockers and evidence for every supported platform. |

## First end-to-end case

Use a temporary directory containing one nested file. Grant access to the fixture alone. Parse `folder->copy(to: destination, recursive)`, show its signature and inferred effects, bind the flag, lower to IR and run both backends. Compare copied bytes, return value, diagnostics and audit events. Repeat with recursion disabled, an existing destination, denied access and cancellation. Confirm cleanup and no writes outside the granted location. Keep unquoted path parsing as a separate grammar experiment.

## Migration contract

1. Pin a known working existing compiler and project revision. Inventory scripts, XML, templates, embedded expressions, public APIs, custom native types, packages, providers and generated documents. Maintain a feature ledger with preserved, changed, deferred and unsupported rows and a fixture for each.
2. Parse using the source dialect. Generate a dry-run symbol-aware migration for sigils, camelCase, methods and imports. Detect collisions such as `user_id` and `userId`. Preserve strings, handles, comments, serialized keys, route labels and external names. Require review where meaning is ambiguous.
3. Never silently convert `compile` packaging to native builds, change numeric precision or drop XML, debugger, provider or UI behaviour. Supply adapters or mark the project blocked with source locations. Keep original applications runnable.
4. Run old and migrated projects on isolated copies of data. Compare stdout, errors, HTTP responses, database changes, component state and package effects. Document every intentional difference. Repeat migration and require an empty second diff.
5. Roll out by project with version pins, backups and a tested return path. Publish deprecation windows and support policy before removing compatibility. No production migration follows automatically from a successful prototype.

## Decisions before freezing version 1

| Decision | Evidence required |
| --- | --- |
| Sigils, camelCase, flags and path literals | Parser ambiguity corpus, editor behaviour and migration collision report |
| Errors, nullability, numeric widths and mutability | Cross-backend examples including overflow, cancellation and missing values |
| Memory management and native backend | Real app throughput, latency, footprint, compile times and maintenance costs |
| Package isolation and trusted core | Independent review, cross-platform denial tests and measured overhead |
| Application scope | Parity ledger for existing sites, scripts, desktop apps, tooling and package authors |
| Competitive claims | Reproducible application, security and model evaluation reports with known limitations |
