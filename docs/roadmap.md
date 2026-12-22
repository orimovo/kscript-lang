# Delivery and migration

[Plan](../README.md) · [CI/CD](ci-cd.md) · [Packages](packages.md) · [LLM tooling](llm.md)

## Delivery order

The [implementation plan](../plans/plan-index.md) breaks milestones 1, 4, 5 and 6 into reviewable changes across the compiler and libraries. Keep the existing record grammar until the migration gate passes. The proposed split between concrete records and behaviour contracts supersedes the earlier design direction for new work. [Language and calls](language.md) still describes current behaviour.

Each milestone ends in runnable evidence. Build the new language independently. The original C# implementation supplies examples and historical measurements. Milestones are dependencies, without calendar estimates.

| Milestone | Work | Exit evidence |
| --- | --- | --- |
| 0 · Establish the baseline | Pin a reference revision, catalogue language features and packages, define the threat model and implement the initial CI runner. | Clean checkout reproduces reference fixtures. A deliberately failing test blocks merge. Record platform gaps and benchmark versions. |
| 1 · Define the language | Grammar, formatter, binding, native descriptors, versioned diagnostics, editor and offline agent discovery. | One source generates matching docs, type hints, CLI and MCP answers. Positive and negative cases cover ambiguous syntax. |
| 2 · Run a vertical slice | Typed IR, bytecode, native prototype, minimal library and checked file broker. | Execute the copy example below through both paths. Compare with C# behaviour where applicable. Review performance and decide whether to proceed with LLVM. |
| 3 · Secure extensibility | Resolver, manifests, policy, signed artifacts, scoped extensions and isolated providers. | Four package migrations, denied undeclared effects, reproducible offline restore and revocation drill. |
| 4 · Complete the runtime | Collections, error model, memory management, concurrency, I/O, networking and cross-platform builds. | Backend parity, stress and memory budgets, per-platform artifact smoke tests and documented limits. |
| 5 · Ship application workflows | HTTP, data, authentication, jobs, live components, desktop and developer tooling. | Reference issue tracker passes end-to-end, migration, security, accessibility and LLM tasks. |
| 6 · Preview and stabilise | Upgrade tooling, performance comparisons, documentation, security review and release rehearsals. | Signed preview, rollback proof, compatibility report, no unresolved release blockers and evidence for every supported platform. |

Server sockets (milestone 4), Ed25519 and step-up sign-in (milestone 5) are [plan steps 20–23 and 25](../plans/plan-index.md#reviewable-changes-in-dependency-order), with a `bytes` type and binary messages as step 26. None is built.

## Deliver parity through libraries

The [historical ledger](../tests/compatibility/ledger.json) records comparisons with selected C# examples. There is no backwards compatibility requirement. Use the new language specification and application acceptance tests for release decisions. The CLI has one script format, `.kscript`. Components use fenced text and a front-end package. XML is a data format.

| Milestone | Boundary and next proof |
| --- | --- |
| 1 · Language | Keep native descriptors and diagnostics in the compiler. Match the independent formatter and optional MCP catalogue against the same parser and `describe` results. |
| 2 · Execution | Keep checked host interfaces in the trusted runtime. Verify that standalone applications contain only the support they use. |
| 3 · Packages | [Labelled selection](packages.md#choose-libraries-by-label) and isolated locks work with local inputs. Add authenticated distribution, publisher revocation and versioned installation for per-project and global tools. Test a missing, changed or revoked local pin without global fallback. |
| 4 · Runtime | Expose bounded I/O primitives for approved libraries. Measure footprint on each supported OS before moving additional work into the core. |
| 5 · Applications | Build HTTP, data, auth, jobs and UI as separately imported packages. Start with the [issue library](../examples/issues/packages/issues/src/index.kscript), then attach a real identity provider, persistence, a worker and a live view. |
| 6 · Delivery | Produce separate production, developer and CI distributions. Compare installed bytes, cold and warm RSS, throughput and latency under the same server load. Sign artifacts, verify rollback and rehearse upgrades before release. |

## First end-to-end case

Use a temporary directory containing one nested file. Grant access to the fixture alone. Parse `folder->copy(to: destination, recursive)`, show its signature and inferred effects, bind the flag, lower to IR and run both backends. Compare copied bytes, return value, diagnostics and audit events. Repeat with recursion disabled, an existing destination, denied access and cancellation. Confirm cleanup and no writes outside the granted location. Keep unquoted path parsing as a separate grammar experiment.

## Application migration

Treat migrations as explicit application projects. Inventory current behaviour and decide what the new project needs. Adapt identifiers, calls and package imports deliberately. Compare outputs and permissions on disposable test data. Use backups and a rollback plan before switching a running application. C# availability is optional for language CI.

## Open language questions

| Question | State |
| --- | --- |
| Query predicates: `Book->where(.owner == user and .pages > 100)` lowered to a closed data tree (F8 E), `in` lists | Next after the C, D and G forms. Needs a grammar change, security review and size check |
| Implicit enum members for any enum-typed parameter (`mode(as: .site)`) | Language-wide follow-up to the leading-dot field word |
| Unquoted route paths such as `/people/:id` | Open grammar decision |
| Generic interfaces (`Page<T>`), `map<K, V>`, `is`, derived types (`with [User] { omit }`) and ORM results typed by model | In progress (F20 later phases). `T[]` becomes `KS_RENAMED` after the libraries move to `list<T>` |
| `view Name(params) { … }` declarations and `Page<T>` | Follow the `component` view checker and generics |
| `routes` and `policies` loaded through the library folder hook instead of the loader | Needs a library-side registration form |
| ORM `UNIQUE` and `CHECK` mapping from value rules | Libraries change |
| Production CLI size budget (3,000,000 bytes) | Fixed, approved by the user on 21 December, so no language feature needs a `host` gate. See [performance](performance.md#one-language-in-every-profile). Size review at step 13 before 1.0 |

## Decisions before freezing version 1

| Decision | Evidence required |
| --- | --- |
| Sigils, camelCase, flags and path literals | Parser ambiguity corpus, editor behaviour and migration collision report |
| Errors, nullability, numeric widths and mutability | Cross-backend examples including overflow, cancellation and missing values |
| Memory management and native backend | Real app throughput, latency, footprint, compile times and maintenance costs |
| Package isolation and trusted core | Independent review, cross-platform denial tests and measured overhead |
| Application scope | Parity ledger for existing sites, scripts, desktop apps, tooling and package authors |
| Competitive claims | Reproducible application, security and model evaluation reports with known limitations |

## Decided: reads in parallel blocks

Agreed by the user, 22 December.

| Decision | Detail |
| --- | --- |
| What an entry may do | Every read: files, SQL, HTTP `GET` and `HEAD`, redis. Never a write |
| Where | Concurrently in every build, standalone included. 1.0 waits for the cancellation this needs |
| ⚠️ Exception for redis | The host may speak the redis protocol. Used for one thing: it writes the request of a listed read ([rules](security.md#redis-reads)). This departs from "keep provider logic in KScript libraries" in [AGENTS.md](../AGENTS.md) |

**Why the exception.** The host sees a redis call as bytes for `hostExchange`, so `GET` and `SET` look the same. Letting the library say which one it sends would trust the caller. Only redis reads are covered: other providers stay in libraries.

| Slice | State |
| --- | --- |
| 1 · Listed reads, still in order ([rules](security.md#reads-in-parallel-blocks)) | Built, unreleased |
| 2 · Providers run a marked read read-only ([kscript-libraries#110](https://github.com/orimovo/kscript-libraries/pull/110)) | Built. Needs KScript 0.12.0 |
| 3 · A running provider read can be stopped ([rules](security.md#stopping-a-provider-read)) | Built, unreleased. The deadline stops one, and in a block the causes [listed here](security.md#reading-ahead) |
| 4 · Redis reads: the host checks the command and writes the request, `kscript/redis` still reads the reply ([rules](security.md#redis-reads)) | Built, unreleased. `kscript/redis` 0.1.3 needs the release that has it |
| 5 · Concurrent reads with cancellation, every `host` build ([rules](security.md#reading-ahead)) | Built, unreleased. A client that disconnects does not stop a block yet |
