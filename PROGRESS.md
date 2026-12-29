# KScript implementation progress

New entries go in their own file, `progress/YYYY-MM-DD-short-slug.md`, so parallel changes do not conflict. Do not add entries or an index here. The history below stays, one entry per change. The [full text](https://github.com/orimovo/kscript-lang/blob/0fca9d3/PROGRESS.md) has measurements, commands and platform notes; many entries were checked on macOS only, so Linux and Windows runs may still be owed. See the [scratch pad](SCRATCHPAD.md) for open investigations.

"Left" and "Gap" record what was open when the entry was written; later entries or CI may have closed it. Check the current code before relying on one. ⚠️ marks a behaviour or compatibility change.

## Current state

| Area | State | Owning chapter |
| --- | --- | --- |
| Language | Typed blocks, handlers by kind, `struct`/`interface` with `with [..]`, generics, `bootstrap {}` with `main.kscript` as the default entry, value rules | [language](docs/language.md) |
| Runtime | Checked VM and standalone builds with matching behaviour. Production CLI under the `cli_bytes` budget in [budgets](benchmarks/budgets.json) | [compiler](docs/compiler.md), [performance](docs/performance.md) |
| Packages and security | Locks, delegated grants, isolated services, signed catalogue | [packages](docs/packages.md), [security](docs/security.md) |
| Tooling | LSP, MCP, formatter, `kscript docs`, deploy plans | [llm](docs/llm.md), [scaffolding](docs/scaffolding.md) |
| Libraries | Developed in kscript-libraries and selected by `catalogue.json` | [packages](docs/packages.md) |
| Migration from C# | Parity map and gates | [status](docs/status.md) |
| Performance | Latest results, budgets, history | [performance](docs/performance.md) |

Verify with `python3 -B tools/check.py` and the Rust checks in [status](docs/status.md). A stale installed catalogue or an old sibling kscript-libraries checkout fails catalogue and home-sample tests.

## 23 December

- `.webmanifest` through `serveFile`: compiler reviews `kscript/http` 0.3.0-rc.4. Release the compiler before the library catalogue.

## 22 December

- Step 11, reads slice 3: a `hostServiceRead` is cancelled at its deadline and the provider kept if it lists `within` ([rules](docs/processes.md#stopping-a-provider-read)). Gap: only the deadline cancels.
- Step 11, reads slices 1 and 2: `parallel` entries may read files, measure text, and send SQL `SELECT` and HTTP `GET`/`HEAD` (`hostServiceRead`, `KS_READ_ONLY`, `kscript/service` 0.1.0-rc.3; [rules](docs/processes.md#reads-in-parallel-blocks)). Entries still run in order. ⚠️ Update the provider (`kscript-services` 0.1.0-rc.15) first. Left: libraries #110 and release, redis reads, concurrent executor. Not run: real provider, PostgreSQL.
- Step 19: `map->jsonAs(field)`; `kscript/orm` omits unloaded relations and names tables such as `blog_posts`. ⚠️ Model JSON with a relation no longer checks back into the model. Open: two models of one name in two files default to one table.
- Step 19, relations `by:` and `orm.ManyToMany<T>` ([rules](docs/language.md#model-ids-and-relations)). ⚠️ Needs a `kscript/orm` with `ManyToMany`; a library generic of that name with a `relation` field is now many to many. Left: nested loading.
- Step 15: unions of structs and `match` by struct ([rules](docs/language.md#unions-of-structs)). ⚠️ A `match` arm naming a struct on a non-union subject is `KS_TYPE` (it compiled and never ran). Left: `toJson(Type, extra)`, narrowing with `if`, unions of models. Gap: a value from a list index, ternary or map literal is untyped.
- Step 18c and 18d: add-on arguments, `call.key`, `slot` ([rules](docs/language.md#add-ons)). ⚠️ `slot` is the first state that outlives a request. Left: methods, `->alias.name()`, listings, clearing a kept value. Unverified: clearing on dev reload, between tests and exported calls, concurrent load on a slot.
- Production CLI trimmed 290,896 bytes ([measurements](docs/performance.md#trimming-the-cli-without-slowing-it)).
- Fix: non-ASCII type names (`É`, `Café`) no longer panic.
- Fixes to `describe`: omits `private` members, lowers `view` blocks, keeps every typed parameter.
- Two flaky tests fixed. A first run of a new executable on Windows can still hit the 5 s host deadline (cause inferred: antivirus scan).

## 21 December

- Step 11: `parallel` blocks, sequential, typed record result, `KS_PARALLEL` for dependent entries ([rules](docs/language.md#parallel-blocks)); sequential join reference tests; portable IR and cancellable reads (test-only prototypes); experimental `parallel-exec` executor (four threads, one discarded attempt still uncharged; [gaps](plans/plan-runtime.md#1-join-independent-expressions-within-one-scope)). Gap: `complete` does not offer result field names.
- `rule match`, `not in` and `any =>` catch-all ([rules](docs/language.md#required-fields-by-case)). ⚠️ A binding or variant called `any` changes meaning. Left: move libraries off `_`, then remove it.
- Step 12: [evaluation harness](benchmarks/evaluation/README.md) and [noisy first baseline](evidence/2026-12-21/step-12-baseline/summary.md). Not the step 12 result: steps 09 and 10 open, no model run, no PHP.
- Step 19, exposed models, model IDs, relations, skipped fields ([rules](docs/language.md#exposed-models)). `KS_EXPOSE`, `KS_SKIPPED`, `KS_RELATION`. ⚠️ An exposed model holding an unexposed one is returned without that field (`KS_SKIPPED`, was refused); composing an unexposed model is `KS_EXPOSE`. Left: account defaults in libraries. ⚠️ Needs a `kscript/orm` with `exposed`, `Id`, `with`. Gap: an exported struct with no default and no method cannot be constructed from another file (`KS_PRIVATE`).
- Step 07 tooling: `kscript fmt`, `describe`, `agents`, completion catch up with syntax. Left: TextMate colouring of `struct`, `json`, `error`, `private`, `set`, `strict`, `can`; hover on those, on a `catch` name and the struct after `for`; completion in typed route literals and `throw Name(`; outline lists a struct twice; `parallel` field types.
- Step 09: explicit component `action`s ([rules](docs/language.md#component-actions)). ⚠️ A component `fn` is no longer callable from markup or `dispatch`. Left: model and job contracts, exported components, sealed fields, `on:click`, `computed`, `bind`, `int` form input.
- Step 18: add-on target checks and execution (`KS_ADDON_TARGET`, `KS_ADDON_NEXT`; [rules](docs/language.md#add-ons)). Not covered: add-ons on routes over a live server.
- CI: `rust-cache` no longer empties the shared Cargo `bin`. Gap: it still prunes the shared registry sources, which needs a `CARGO_HOME` per runner job.
- Step 16: `json Name for Type`, `strict`, `...field` ([rules](docs/language.md#json-mappings)). Left: mapped typed body (422), mapped lists, `JsonSerialisable`, tagged enum wire tag.
- Step 26: `bytes` and binary WebSocket messages ([rules](docs/language.md#bytes)). ⚠️ `bytes` is reserved. Left: `binary` support in libraries `kscript/socket` with a new digest pin, throughput against base64, independent security review.
- Step 17: guards on any function (`->can`, [rules](docs/language.md#guards-on-functions)), typed route literals and `[guards, handler]` lists ([rules](docs/language.md#typed-route-literals)), editor support. ⚠️ A refused `->can` route caller gets 403. Left: literal `prefix:` and `resource` paths, named errors choosing a guard status, move libraries and examples off string paths. Limits: imported-function segments do not rename; `bootstrap` route files are not in a rename workspace; `:`/`<` completion triggers unverified in VS Code.
- Step 14: inline field rules with all failing fields, `private set` and `private` fields ([rules](docs/language.md#private-fields)). ⚠️ `echo` of a caught boundary failure shows the new `errors` key; for structs with private fields `==` compares the type mark and there is no constructor value. Gaps: literals in lists and branches in the declaring file rejected at run time; model rows, derived types, constructor completion uncovered. Found, not fixed: an imported generic struct named only in an annotation reports `Unknown or private type`. Before 1.0, look for duplicate generic code with `cargo bloat` on musl.
- Step 15 part 1 and 2: derived fields, nested and literal fields ([rules](docs/language.md#derived-fields-and-nested-structs)). Left: editor completion and navigation for nested names.
- Step 06: typed exception payloads ([rules](docs/language.md#typed-payloads)), match coverage (`KS_MATCH`, `KS_UNREACHABLE`; [rules](docs/language.md#a-match-covers-every-variant)), tagged enums with explicit `Enum.decode` ([rules](docs/language.md#tagged-enums)). ⚠️ A tagged enum is checked by construction mark, so JSON must go through `decode`. ⚠️ A thrown map that only claims a declared error name is fatal at the handler; same-named errors from two modules share one `type`, so catch by the qualified name; a typed value now fits `any?`; `_` after every variant of a non-null subject is `KS_UNREACHABLE`; a map literal key `"#tag"` is `KS_SYNTAX`; an uncaught boundary failure reports its own code, not always `KS_TYPE`. Not built: `CacheError` pilot and `kscript-cache` trial, declared errors in `@throws`, optional payload fields, distinct identity for same-named errors or nominal enums, renamed wire tag key, model `Parse` decode, completion of error names, rename of a binding.
- `kscript/socket` pinned with timer wrappers (step 23). Gap: no CI job checks the pin against the library; no independent review of the wrappers.
- Step 05 part 2: generic records `struct Page<T>` ([rules](docs/language.md#generic-records)). ⚠️ Chained ordering comparisons are `KS_SYNTAX`; list-of-record boundary paths gain an index. Not built: `with` on a generic record, callback result inference, the `find` migration in libraries.
- Steps 22 and 23: server WebSockets, timers, limits, in-process test client ([rules](docs/processes.md#server-sockets)). ⚠️ `kscript/socket` is digest-pinned, so library and compiler release together. Gaps: no KScript test client binding; 32 KiB round trip and production size not measured; `serve` reads `--locked` only as the last argument; no independent review of these steps.

## 20 December

- Step 05: behaviour contracts and callback bounds ([rules](docs/language.md#behaviour-contracts)). Not built: a list of a contract, optional contract parameters.
- Step 04: `struct` reads as `interface`; `requires`; `kscript migrate --dry-run` ([rules](docs/language.md#struct-the-second-spelling)). Gaps: `--apply`, `requires fn`, editor quick fix, old-spelling lint.
- Step 03: typed function values ([rules](docs/language.md#typed-function-types)). Gaps: `->map`, `->filter`, `->count`, `->sortBy` ignore the signature; none inside `list<…>`, unions or generic parameters; hover on an inferred `fn` parameter shows `any`.
- Relay needs added to the plan (steps 20–23, 25, 26; step 24 withdrawn). Open: per-message cost of a fresh VM and the production size budget.
- Fix: composed field order no longer depends on `with` order. Fix: release workflow starts again (`actions: read`).

## 19 December

- Records: strict literals (`KS_FIELD`, [rules](docs/language.md#literals-are-strict)), declared fields only (no extra keys kept, [rules](docs/language.md#declared-fields-only)), composed defaults ([rules](docs/language.md#composition-with-with-a-b)). ⚠️ All three can change what old source does.
- Less ceremony: `export { a, b }`, fence-returning functions, unfenced view markup ([exports](docs/language.md#exports)). ⚠️ With a typed view library, an untyped function returning an html fence compiles to a view, not text. Gaps: TextMate highlighting of unfenced markup and export lists; view names draw `KS_NAMING`; listed imports not visible inside views.
- `http.sessionSameSite` ([rules](docs/security.md#loosening-http-defaults)). Gap: `serveFile` adapter needs a combined reviewed source.
- Windows installer retries refused moves (lock cause inferred). Docs colouring supports the newer editor grammar. CI keeps the fetched catalogue after `rust-cache`; `rust-toolchain.toml` lists musl (not yet run on home-ci); tests in two shards with a separate `package` job.
- CI can use runner-warden, off until `WARDEN_*` is set ([rules](docs/ci-cd.md#pipeline-mechanics)). Open: the org runner group refuses public repos (`--allow-public` needed); no job has run on home-ci.
- Plan: [sequence through 1.0](plans/plan-index.md), approved features, record baseline ([inventory](plans/plan-release.md#record-baseline-step-01)). Design only.

## 18 December

- Null safety ([rules](docs/language.md#null-safety)). ⚠️ `T?` must be narrowed; released `kscript/collections`, `convert`, `live` needed [libraries#85](https://github.com/orimovo/kscript-libraries/pull/85). Not covered: nulls arriving as `any`.
- Typed views and `sealed type` ([rules](docs/language.md#typed-views)). Gaps: output capped at the 1 MiB string limit; no `KS_RAW_HTML` warning or `describe` listing; no completion in `k:` headers; `list<T>` of a sealed type cannot be built.
- `hidden` fields ([rules](docs/language.md#hidden-fields)). ⚠️ `KS_TO_JSON` removed. Not done: ORM `->hide()`/`->reveal()` on write, built-in `password`, debugger/MCP/output masking tests.
- JSON and base64url in every profile. Not done: JSON request bodies in `kscript/routes`, parse benchmark, independent review.
- Named imports ([rules](docs/language.md#imports)). Open: listed names not visible inside view or html fences.
- Index and field assignment (no large-loop benchmark). Seeded generator and maths ⚠️ (`KS_METHOD_AMBIGUOUS` for same-named extensions; no Outcoded fixtures or cross-platform `exp`/`atan2` check). Fast images drop unreachable functions.
- Production CLI budget raised to 2,150,000 and then 2,250,000, user-approved (since superseded).
- `kscript run --deadline SECONDS` and `--steps N`. `--listen-public` accepts `0.0.0.0` and `NAME:PORT` (Docker untested).
- Static files: `serve --public`, `http.serveFile`. Open: sealed asset URL type for views.
- `:name*` route parameters (`kscript/routes` release pending). Root `http` manifest policy ([rules](docs/security.md#loosening-http-defaults)). An application's own files share its grants ([which](docs/security.md#which-files-are-the-application)) ⚠️ loosens the entry-only rule.
- Security fix: view checker end-tag escapes.
- Clock and environment grants ([rules](docs/security.md#clock-and-environment)). Not done: library wrapper, native backend test in CI.
- Shared state (`kscript/shared`, libraries). Open: latency unmeasured, no multi-host backend, the 5 s request deadline caps lock waits.
- OpenID Connect sign-in ([guide](docs/processes.md#signing-in-with-openid-connect)). Not tested against a real provider or TLS.
- `${host:NAME}`, `${folder:NAME}` plan values and required deploy `files`. Open: catalogue release, `site/environments.kscript`, CI job, server nginx cutover, live run with GNU rsync.
- Default installs fixed for 0.6.0 (pinned catalogue). Release CI is faster ⚠️ optimised test programs run only in the nightly `optimised-native`, which does not block a release. Tests use `cargo-nextest` ⚠️ in-process locks no longer serialise tests ([detail](docs/ci-cd.md#test-run-time)).
- CI: release publisher opens a PR to `main` (not exercised by a live release); ecosystem job on Linux and Windows (open: libraries `tests/builds.py` fails 2 of 8 on Windows, bare `bash`); Windows path test fixes; native build of composed interface fixed.

## 17 December

- Value rules F21: `type … with [string] { trim, lower, upper }`, block field flags, `pattern` (own bounded matcher). Not done: security review of the matcher, ORM `CHECK` and migration side.
- Doc comments and attributes F19 ([rules](docs/language.md#doc-comments-and-attributes)). Follow-ups: use-site warnings for block-child and shared arrow names; `kscript test LIB` cannot run examples that need a lock; `kscript-http` digests must be bumped before its comments move to `///`; no parameter-level `@deprecated`.
- `kscript docs` F18 (dev builds) with [drift tests](tests/docs_drift.rs) and [parity](docs/docs-parity.md). Gap: Playground, MCP docs tools, project docs, deploy off by default.
- Docs translation in the release job and for site pages. Not verified: a real batch run, the job and language menu on GitHub; redirects and language routing are deploy prerequisites.
- Site: download, releases and benchmarks pages, `tools/site_diff.mjs` (local only), home copy and compiled samples, docs chrome parity. Not verified: deployed host, light theme, mobile menu.
- Generics F20: `list<T>`, generic functions, lists of declared types, composed methods and constructors, `model … with [Trait]`; `T[]` is `KS_RENAMED`; `list<T>` in unions fixed. Open: list refinement depth costs 2 per level, every `list<Named>` argument is copied, a typo'd `this.field` in a trait surfaces at the composing type, composed defaults are not passed to `field()`.
- Web layer F3–F6, F14–F16: `handleText`, typed handler parameters (`param`, `reject`), lazy guards, `catch Type` boundary, model-bound parameters bound once per route, `:name` redirects (⚠️ `web.Response` gains `location`), resource routes, guarded parameters read the path only. Gaps: `fn(ctx) =>` quick fix, form field text-to-number, editor completion of `resource`.
- Handlers by kind F22 (`ctx` removed). ⚠️ `web.kscript` is no longer a default entry; `routes.Context` is `KS_RENAMED`. Not yet then: `view`/`Page<T>` support in handlers.
- Component dispatch and handlers returning a `View`; `view` declarations F24; editor support for `view`/`component` fences; context-aware escaping. Not yet: `handleView` routes hook, a real `kscript/live` component block, compile-time check of literal `input` maps, completion of `Counter.Action.` in fences. Caller duties: POST and CSRF, server-held state, per-action authorization. A member whose result breaks a refinement or type throws a catchable `Validation` (overflow stays fatal), and defaulted or flag parameters must be sent.
- Bootstrap and project folders F17/F23 (⚠️ `app` is now `bootstrap`); `routes`/`policies` not yet behind the same hook.
- Named routes F12 (`->name`, `routes.url`). Gaps: group name prefixes, `describe` listing, diagnostics-only LSP path for an unlinked module.
- Block-declared types F7, query field words F8, query SQL hover F11, header lists, migration blocks F10, deploy destinations F13, `fail` hook F9, named builder steps F1. Gaps: model values inside functions, exported models, `IN` lists, `kscript/orm` verbs and templates, dot predicates, no `kscript migrate` command, no editor check of column completion, a repeated block name in a header list makes a given `Self.queues` argument `KS_TYPE`, a list element that is not a block name declares no enum, `make` stub still uses `fn build`, mock dispatch only for deploy.
- Optional interface fields `b?: string`. Gap: key completion for `let`/`var` only.
- Self-explaining diagnostics ([codes](src/codes.tsv), `kscript explain`) and fix lines. Not done: per-code examples, editor hover, MCP and LSP payloads, library-emitted codes.
- Lock refresh for your own edits (`KS_LOCK_UPDATED`) and no drift on app file edits. ⚠️ Older locks need `kscript lock` once. Not changed: IDE save refresh and `kscript.command-*.lock`.
- `kscript main.kscript` serves a web entry that holds `listen`.
- Library `@example`s resolve their own dependencies (libraries `kscript.json` must list them). Deploy plans take `${env:NAME}` and `${file:NAME}`, expanded only at `--exec` with `--pass-env` (⚠️ Windows file privacy is the temp directory ACL; not yet used by `kscript/server` then).
- Catalogue decoupling: `catalogue.json` pins a tag and digest, signed catalogues ([decision](docs/packages.md#decision-release-the-catalogue-apart-from-the-compiler)). Not provisioned: a real signing key. Catalogue stand-ins are built inside each test.
- Ecosystem check job on `main` and nightly. `panic = "abort"` and packed runtime sources shrink the CLI (HTTP throughput unmeasured).
