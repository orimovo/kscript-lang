# KScript feature map for maintainers

This is an internal migration inventory dated 16 December 2026. The [C# reference](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38) is 0.71.0 at the [comparison pin](tests/compatibility/inventory.json). The native baseline is [kscript-lang 4807525](https://github.com/orimovo/kscript-lang/tree/4807525498d708a33e7ab7ed605a508b015ce40a) with [kscript-libraries 7cf60c4](https://github.com/orimovo/kscript-libraries/tree/7cf60c4e549728626930157312107fc06367d5e0). Use the status table below for work completed since that snapshot. Preview source availability does not establish release availability.

**Equivalent** covers a specific outcome. **Partial** means some behaviour needs migration. **Missing** means no matching workflow was identified in these trees. **Intentional** records a design decision. This is a static source and test inventory. A listed regression is a place to verify a claim. This review did not run the full C# corpus, applications, builds or platforms. Follow the [roadmap](docs/roadmap.md) and [package boundaries](docs/packages.md). Keep one native language and move application features into optional libraries.

## Changes since the inventory

The comparisons below are pinned to their original commits. Use this table for the current disposition. A working-tree check is distinct from a published release.

| Area | Native verification | Still open |
| --- | --- | --- |
| Entry point | [Discovery](tests/discovery.rs), [compiler checks](tests/entry.rs) and debugger coverage for the root function, top-level setup, imports and denied repeats | CLI arguments, exit values and configurable entry function |
| Generation | [38 checked templates](tests/make.rs) including guards and middleware, dry runs, batch generation, project overrides and [four working starters](tests/projects.rs) | Interactive CLI wizard, project-wide template packs and automatic route registration |
| Application code | [Source audit](docs/conciseness.md) measures 21 pairs with a 110% ceiling. [Typed blocks](tests/typed_blocks.rs) call a library export with the usual argument checks. | Remaining samples, exact large integers, equivalent whole-site behaviour and measured cost of shared helpers |
| Host access | [Local package delegations](tests/package_authority.rs) cover six operation groups, lock drift and denied transitive calls. [HTTP serving](docs/security.md#serving-http) starts on loopback without a certificate. | Per-package runtime resources, separate provider operations and externally audited deployment policies |
| Tooling | [Test filter](tests/test_runner.rs), [CLI updates and uninstall](docs/install.md) and [first app](docs/guide.md) | Earlier preview releases do not include every command |
| Publishing | [Static documentation from native components](site/README.md), locked graph, tested rendering, original theme and local search | Translation coverage and production cutover |
| Coding agents | [Project guides](docs/llm.md#generate-a-project-guide), entry and package exports, generated command and type references, preview and CI drift checks | Automatic refresh and route or call graphs |
| Editor | [Project navigation](docs/llm.md#connect-an-ide) in extension 0.4.1 and the preview host adds trusted folder selection, closed-file definitions, references and checked renames. Tests exercise unsaved buffers, imports, changed locks and trust loss. 0.4.0 covered the original 23 commands, snippets, importer, Docs and Make in the packaged extension. | Argument-specific suggestions, automatic import fixes, field and extension-method renames, background indexing, full GUI and debugger acceptance |
| Identity and data | [Authenticated notebook](https://github.com/orimovo/kscript-libraries/tree/7850ce6/examples/notebook) covers ownership, CRUD, rollback, SQLite and PostgreSQL. [Browser accounts](https://github.com/orimovo/kscript-libraries/tree/a410017/examples/browser-auth) cover guest sessions, cookie rotation, CSRF, revocation, password changes and one-time recovery with a private mail outbox. | Single-command auth starter, migration of guest data, account verification, passkeys, external email and proxy acceptance, additional database engines |
| Pages | [Scoped updates](https://github.com/orimovo/kscript-libraries/tree/a410017/libraries/kscript-live) preserve parent and sibling inputs without JavaScript in Linux Chromium. Includes stale revision, competing writes, session and CSRF checks on the VM and standalone. | Push updates, wider browser coverage, discovery and the complete original application component set |
| Routing | [Typed middleware](https://github.com/orimovo/kscript-libraries/tree/e57a134/libraries/kscript-middleware) checks global, group and resource policies. [OpenAPI 3.0.3](https://github.com/orimovo/kscript-libraries/tree/7850ce6/libraries/kscript-openapi) supports route listing and an HTTP round trip with 22 rejection cases. | Multi-segment captures, wildcard methods, richer schemas, automatic extraction, YAML contract output and command integration |
| Integrated application | [Reading list](https://github.com/orimovo/kscript-libraries/tree/e57a134/examples/fullstack) covers two private accounts, typed records, translated HTML, JSON, persistent work and replacing a component with another local package. [Live counters](https://github.com/orimovo/kscript-libraries/blob/e57a134/tests/webstack-site.kscript) use a four-line controller and an application model. | The tests simulate the browser proxy. The counter model assumes a disposable single-cookie fixture. Full application [performance](docs/application-benchmarks.md) and deployment rehearsals remain open. |
| Queues | [Managed polling and interval scheduling](https://github.com/orimovo/kscript-libraries/blob/a410017/tests/workers.py), durable stop and resume, cooperative shutdown, retries and retained failures. [Lease recovery](https://github.com/orimovo/kscript-libraries/blob/7850ce6/tests/queue_ops.py) covers crashes, concurrency and overlapping ticks. | Process supervision, batches, cron syntax, automatic discovery and CLI controls |
| Content and storage | [Markdown, styles, search, cache and disk tests](https://github.com/orimovo/kscript-libraries/blob/7850ce6/tests/portable.py) include expiry, tags and refused disk operations | Markdown and CSS subsets, bounded in-memory search and cache, entry-owned text IO. Missing distributed backends, buckets and signed downloads |
| Mail and AI | [Mail](https://github.com/orimovo/kscript-libraries/tree/7850ce6/libraries/kscript-mail) supports composition, a fake, queueing and JSON submission. [Chat](https://github.com/orimovo/kscript-libraries/tree/7850ce6/libraries/kscript-ai) has a fake and two non-streaming protocols. | Tested on private HTTP fixtures. External delivery, slow inference, tool calls and streaming remain unverified or unsupported |
| Service boundary | [Provider grants](https://github.com/orimovo/kscript-libraries/tree/7850ce6/services) restrict databases and outbound origins. Isolated deployment and rollback tests passed. | A trusted wrapper can call every operation enabled on its provider. Use separate providers for separate trust boundaries. No live rollout was attempted |
| HTTPS | [Tested certificate failures](docs/security.md#https-and-certificate-failures) include an untrusted issuer, mismatched IP address, expired leaf and future validity period. The service also exercises a successful POST to a trusted test endpoint. | Public ingress requires a TLS proxy. Live renewal, revocation enforcement, target-specific network policy and operational rate limits are open. |

### Migration decision

Keep the original production sites running. The [migration preflight](docs/migration-acceptance.md) rejected 82 unchanged scripts across two saved source snapshots. Passing the synthetic fixtures establishes the tested workflows only. Before switching, run the actual ports with synthetic data, compare the account and component flows in a browser, rehearse recovery, and verify target builds and current performance. No full C# application corpus or production traffic has been replayed.

## Original comparison snapshot

The remaining sections describe the pinned baseline and its acceptance criteria. Read them together with the table above. In particular, “missing” in the baseline does not override a newer verified implementation.

### Entry and application lifecycle at baseline

The highest priority gap is that a file named `main.kscript` and a function named `main` are independent decisions. The [starter](examples/starter/main.kscript) writes a file. At the baseline [dispatch](src/main.rs) requires an explicit script for execution and [compilation](src/compiler.rs) executes root statements. A declaration alone does no work. A Rust launcher named `main` does not supply this KScript behaviour.

| Stage | C# source and behaviour | Native baseline and acceptance case |
| --- | --- | --- |
| Discover | `KScript.Core/Projects/EntryScript.cs`, `KScriptApp/Program.cs`. Explicit file wins. With a folder or no file, use nearest project root and `app.main` relative to it. A missing configured path fails. Otherwise try top-level main.kscript, main.ks.xml, index.kscript, index.ks.xml, exact spelling then case-insensitive per candidate. Bare CLI without a match shows help. Explicit run fails. | **Missing** project selection. Test bare, directory, nested working directory, both files, empty folder, bad configured path, collisions and explicit override. Keep only .kscript. Resolve lock and grants at the reviewed project boundary. |
| Build and import | `KScript.Cli/Compile/CompileCommand.cs` inserts a detected site after app.main and before defaults. Library archives use library.entry or default names. | **Partial** explicit build and [manifest exports](src/modules.rs). Keep application discovery separate from library exports and explicit web entry. Check one selected graph in run, check, build, debugger and editor. |
| Invoke | `KScript.Core/Runtime/Interpreter.cs` runs top-level statements, then calls only the root's own top-level user function named main or `app.main_function`. Imports, methods and nested declarations cannot supply it. Absence is valid. Normal completion waits for spawned work. Explicit exit interrupts execution. | **Missing** automatic invocation and script argv. Test setup before entry, no entry, renamed entry, imported main, no implicit calls in tests, embedded tools or imported modules. Preserve the native ban on mutable global captures. |
| Arguments and status | No parameters means no arguments. Otherwise pass the whole script argument list once, with defaults for optional extras. More than one required parameter is an error. A non-boolean whole result fitting signed 32 bits becomes status, otherwise zero. | Separate script arguments from tool switches and host grants. Compare empty and flag-shaped arguments, nonzero result, invalid signatures and diagnostic spans on VM, fast build and native build. Document any narrower portable exit range. |
| Analysis | `KScript.Language/Analysis/Analyzer.EntryFunction.cs` excludes tests, suppresses unused warnings, rejects excessive required parameters and warns about a top-level duplicate call with a removal fix when safe. | Match checks to the selected root. Use `KScript.Tests/EntryScriptTests.cs` and `KScript.Language.Tests/Editor/EntryFunctionScenarios.cs` alongside [CLI](tests/cli.rs), [debug](tests/debug.rs) and [LSP](tests/lsp.rs) cases. |

## All 32 advertised C# commands at baseline

Source of names and options is [CliReference.cs](https://github.com/orimovo/kscript/blob/6e7ff4127702ed66397373fea0394cd889768e38/KScript.Core/Output/CliReference.cs). The native [help](src/help.rs) and [dispatch](src/main.rs) also expose help, context, describe, explain, complete, bytecode, emit-rust, tree, lock and bench. Use the selected catalogue and profile to determine which optional tools can execute.

| C# | Status | Native route and outstanding work |
| --- | --- | --- |
| `run` | Partial | Direct FILE.kscript or run FILE. See entry above. Inline -r, stdin, terminal stepping, environment plan and timeline export differ. JIT selection is intentionally replaced by VM and build choices. |
| `env` | Partial | Runtime profiles prod, dev, local, ci and typed environment plans. Missing project environment discovery, settings overlays, defaults and hooks. |
| `deploy` | Partial | kscript/docker and kscript/release provide local Compose plans, explicit execution, rollback plans and health decisions. Remote upload, backups and orchestration remain. |
| `shell` | Missing | No interactive session with persistent bindings. |
| `check` | Partial | Check a file and reachable imports with optional lock. Project-wide lint standards, warnings-as-errors and bulk safe fixes remain. |
| `agents` | Missing | context and describe expose data. No generated project guide tree with print and drift checks. |
| `watch` | Missing | No continuous project or affected-file runner. |
| `fmt` | Partial | Optional kscript-fmt prints formatted source. Directory writes and project check mode remain. |
| `test` | Partial | Recursive .test.kscript discovery and fresh VM cases. Add changed, failed, filter, parallel, watch, timeout, compact and JUnit modes. |
| `serve` | Partial | run web.kscript --serve with explicit listener, workers and grants. Missing automatic page tree, built-in HTTPS, reload and joined docs, migration, worker and scheduler startup. |
| `worker` | Partial | Queue leases available. Missing managed polling, concurrency and stop or recycle options. |
| `queue` | Partial | Enqueue, reserve, ack, retry and failed count. Missing operational list, inspect, retry by ID, delete and clear commands. |
| `schedule` | Missing | No task discovery, cron, run, list or continuous scheduler. |
| `db` | Partial | SQL migration, verification and rollback APIs. Missing CLI diff, migrate, status, rollback, fresh, seed and pretend workflows. |
| `search` | Missing | No model index import, status or clear. |
| `routes` | Partial | Typed route tables. Missing project listing and verbose or JSON export. |
| `openapi` | Missing | No route-derived JSON or YAML contract export. |
| `docs` | Partial | Offline IDE lookup and Markdown chapters. Missing CLI local server, print, playground, project export and translation pipeline. |
| `mcp` | Partial | Optional stdio catalogue resource. Missing C# documentation tools and HTTP transport. |
| `css` | Missing | No stylesheet compiler, variables and folder outputs. |
| `convert` | Intentional | XML script round trips excluded. kscript/xml handles data. A migration report is a separate tool. |
| `repo` | Missing | No repository namespace registration. Resolution uses approved local sources and snapshots. |
| `lib` | Partial | add, list, get, labels, version selection, tree --why and graph locks. No equivalent remote update and restore across repositories. |
| `provider` | Partial | Explicit provider packages and a service executable. Missing namespace-based add, update and restore. |
| `compile` | Partial | build FILE --out or --session, bundled fast image or Rust output. Missing all-target packaging, site assets, desktop bundles and icons. |
| `make` | Partial | `make app DIR [--web\|--api\|--fullstack]` and `make lib NAME DIR`. See template inventory below. |
| `publish` | Missing | No application override of supplied User, Guest and Ownable models or queue and session table generators. Package publishing serves a different purpose. |
| `ide` | Partial | Install VS Code via optional tool. Multi-editor configuration, removal, custom VSIX and version selection differ. |
| `debug` | Partial | DAP on stdio with stepping, breakpoints, frames and variables. Host services and arbitrary evaluation excluded. |
| `lsp` | Partial | Optional stdio language server and checked workspace snapshot. See editor scope below. |
| `update` | Partial | Re-run installer at baseline. Managed in-place update is in flight. Check-only, force and editor selection need comparison. |
| `version` | Partial | --version and archive selection. Missing list, install, use, pin, unpin and remove across installed versions. JIT intentionally excluded. |

## Generators and account starter

The `KScript.Cli` [scaffolding tree](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38/KScript.Cli/Scaffolding) contains 85 files in four project templates, 37 individual stubs and 21 auth files. The native [web starter](src/web_starter.rs) copies reviewed HTTP, HTML and I/O sources, components, data, manifest and lock. The app and library starters create minimal projects. None offers the general file generator at this baseline.

| Original source | Scope and migration |
| --- | --- |
| Projects | bare, web, api and fullstack include combinations of example routes, tests, desktop assets, editor setup, agent files, config, Makefile and database choices. Preserve explicit selection and fresh directories. Add generated API and full-stack projects with locked end-to-end tests. |
| Templates, language | script, module, const, enum, type, native, extension, error, test. Start with script, module and test, then add native contracts. |
| Templates, application | route, controller, middleware, request, policy, model, migration, seeder, job, schedule, event, listener. Test companion generation and resource routes together. |
| Templates, presentation | page, layout, partial, view, component, css, document, mail, markdown, window. Generate typed functions for native components. Defer formats lacking a renderer. |
| Templates, settings | config, env, cache, storage, logger, locale. Keep environment secrets out of generated defaults. |
| AuthMaker and Auth | Sign-up, login, logout, account, reset, email verification, API tokens, passkeys, controller, views, components, routes and user model. Native bearer identities cover only part of this. Separate browser, API and passkey choices. |
| Special operations | DockerMaker, DeployMaker, RouteMaker, project and make wizards, make templates and publish. Plan changes across all files before writing. Test repeated names, conflicts, intentional replacement, dry-run, invalid options and unchanged output on failure. |

`Scaffolder.cs`, `StubTemplate.cs` and `StubNames.cs` expose aliases, casing, fields, header defaults, validation, destination, hints, conditions and lists. C# project overrides live under `_templates`, with global and explicit project template options. For native tools expose one declarative inventory to CLI help, editor, docs and agents. Treat overrides as data, reject path escapes and links, and avoid executing project code to enumerate templates. Check `MakeGeneratorTests.cs`, `MakeSeveralNamesTests.cs`, `MakeModelCompanionTests.cs` and `MakeWizardTests.cs`.

## Runtime and package coverage

All 21 runtime projects are below. Package names refer to [the separate source catalogue](https://github.com/orimovo/kscript-libraries/tree/7cf60c4e549728626930157312107fc06367d5e0/libraries). This table and the tooling section cover its 33 package manifests. A package name alone does not imply full behaviour.

| Original project | Native capability and gap |
| --- | --- |
| KScript.Core | **Partial** [values](src/values.rs), [VM](src/vm.rs), [standalone](src/native.rs), [GC](tests/gc.rs), kscript/calendar, kscript/csv, kscript/i18n, kscript/graph, kscript/mask and kscript/xml. Missing broad settings, logging, user error handling, spawning and timing tools. |
| KScript.Math | **Partial** arithmetic, rounding and [integer library](examples/mathlib/README.md). Check precision, combinatorics, seeded generators and large values independently. |
| KScript.Terminal | **Partial** echo and CLI output. No equivalent script prompts, interactive controls or progress API. |
| KScript.IO | **Partial** kscript/io UTF-8 reads and create-only writes, scoped copy experiment and kscript/process. Binary files, streams, watchers and broad filesystem utilities remain. |
| KScript.Net | **Partial** kscript/net bounded TCP and kscript/client outbound HTTP(S). Missing full socket and streaming protocols. |
| KScript.Http | **Partial** kscript/http, kscript/router, kscript/query and kscript/web handle requests, method selection, paths, fields, validation and responses. Missing model binding, middleware stack, uploads, WebSockets, signed URLs, cache policy and route metadata tools. |
| KScript.Web | **Partial** kscript/html escaped text slots and kscript/live server-rendered actions and bindings. Application supplies authorization, state and CSRF token. Missing page discovery, layouts, reactive DOM updates, drag, timers, uploads and streaming. |
| KScript.Auth | **Partial** kscript/auth and kscript/crypto provide registration, password checks, expiring bearer sessions, sign-out and ownership. Missing browser session lifecycle, guest transition, policy discovery, resets, verification, passkeys, delegated login and OpenID Connect. |
| KScript.Data | **Partial** kscript/sql bound statements, transactions and migrations on SQLite and PostgreSQL, kscript/orm typed CRUD and paging. Missing MySQL, richer queries, relations, schema inference, seeders and model lifecycle. |
| KScript.Cache | **Partial** kscript/redis plaintext RESP2 operations. Missing cache drivers, scoped remember and forget, tags, distributed locks and rate-limit policy. |
| KScript.Queue | **Partial** kscript/queue SQLite deduplication, leases, retries and failed count. Missing worker administration, chains, batches and scheduler. |
| KScript.Run | **Partial** kscript/providers, kscript/docker and kscript/release plan and manage selected Compose operations. kscript/service brokers optional executable requests. No general remote environment manager. |
| KScript.UI | **Partial** kscript/desktop Linux alert and confirm. Windows, controls, events, menus and cross-platform GUI packaging remain. |
| KScript.Document | **Partial** kscript/latex validates a TeX subset. Missing PDF and Word rendering. |
| KScript.Test | **Partial** kscript/test and [runner](src/test_runner.rs). Missing browser visits, database fixture orchestration and fake services. |
| KScript.AI | **Missing** chat, model adapters and fake LLM. Agent discovery is independent. |
| KScript.Mail | **Missing** message composition, transports, queued mail and fakes. |
| KScript.Markdown | **Missing** application Markdown rendering and highlighting. |
| KScript.Search | **Missing** index drivers, model synchronization and search queries. |
| KScript.Storage | **Missing** disk and bucket abstraction, S3 and signed downloads. |
| KScript.Style | **Missing** stylesheet language and compilation. |

The original `libraries/` contains integer-math, app-cache and request-id. Only the first has a direct [comparison](tools/parity.py). Test cache expiry, invalidation and request ID propagation separately. The site contains docker, nginx and server providers. The separate [original extension catalogue](https://github.com/orimovo/kscript-libs/tree/299eb2e5972a1d504640932cbba124765b3096ca) adds isolink-connect and providers for backups, caddy, docker, fly, kubernetes, lets-encrypt, mailpit, mariadb, meilisearch, mysql, nginx, postgres, redis, rustfs, server, systemd and valkey. A database connection or Redis client does not provision these services.

### Language and data types

`KScript.Syntax` and `KScript.Language` correspond to the [parser](src/syntax.rs), [compiler](src/compiler.rs), [editor](src/editor.rs) and optional formatter. **Equivalent** outcomes include typed arguments, alternatives, explicit false flags, recursion, ranges and basic interpolation in the [adapted examples](examples/compatibility/cases.json). **Intentional** changes include sigil-free bindings and calls, camelCase, explicit exports and aliases, and fenced data blocks. Preserve property dots and method arrows. XML scripts stay excluded.

**Partial** support includes nullable values, typed lists, unions, refinements, structural interfaces, enums, imported methods, public constants and split declarations. Compare [contracts](tests/contracts.rs), [refinements](tests/refinements.rs), [choices](tests/choices.rs) and [methods](tests/extensions.rs). Check nested functions, callbacks, lazy sequences, sets, custom operators, generics, pattern factories, captures, private fields, exceptions and cleanup separately before porting code that depends on them.

The original `NativeTypeRegistry.BuiltIn` has 34 registrations. The native value table has related entries for email (ASCII subset), handle, uuid, ip, cidr, mac, port, slug, filePath, semver, hex, duration and money. Separate packages address parts of password, csv, locale, timezone and date format use cases. Check regex, URL, domain, slash path, MIME, base64, JWT, signing key, JSON, phone, country, currency, cron, color, IBAN and card as distinct missing native contracts. A string conversion or external codec does not supply literal recognition, validation, operators and editor metadata. Compare [native types](docs/native-types.md) and [native tests](tests/native_types.rs).

### Editors, import assistance and offline documentation

`KScript.LanguageServer` maps to the [LSP host](src/lsp.rs), [workspace](src/lsp/workspace.rs), [debugger](src/debug.rs), kscript/lsp and kscript/debug. kscript/ide contains the [VS Code extension](https://github.com/orimovo/kscript-libraries/tree/7cf60c4e549728626930157312107fc06367d5e0/libraries/kscript-ide/vscode). Both generations have run, debug, tests, check-file, new-file, new-project, navigation and offline docs workflows. The manifests advertise 23 original and 12 native commands. A command count measures discoverability only.

* **Snippets were missing at baseline.** The original `KScript.Language/Features/ArgumentSnippets.cs` provides argument-specific choices, lists, text, blocks, placeholders and flags. The original extension also inserts manifest snippets. Neither manifest contributes a static snippet collection. Native `providers.js` uses plain insert strings and replacement ranges. Add metadata-driven LSP snippets, correct VS Code SnippetString handling and plain-text fallback. Test actual insertion, selection, tab order, escaping, Unicode, incomplete calls, comments, strings and excluded alternatives.
* **Import assistance is partial.** The original `Analyzer.ImportFixes.cs` finds declarations and reuses aliases. `ProjectUsage.cs` tracks importers. Native analysis resolves checked imports, navigates exports and supports limited same-directory rename edits. The optional workspace snapshot has bounded roots and overlays. Add unambiguous auto-import and alias fixes, stale-edit rejection, collision handling, references and project rename with explicit workspace authority. Exclude private names, omitted packages and links. Never install a dependency automatically.
* **Project migration is separate.** [Site scanning](tools/site_parity.py) reports aggregate gaps without running a project. It cannot import a C# project. A future importer should inventory manifests, declarations, dependencies, routes, views, providers and unsupported syntax, generate a reviewable plan and write only to a fresh destination. Require per-route and permission tests. Keep original sources intact.
* **Editor workflows are partial.** Compare C# `editors/vscode/src/{make,run,site,watch,manifest,docs}.js` with native `extension.js`, `providers.js`, `testing.js` and `docs.js`. Add command and generator discovery, project run, serve, whole-project checks, format, schema hints and runnable docs. The current docs view follows hover, searches and pins plain text. Verify [completion](tests/completion.rs), [contract completion](tests/contract_completion.rs), [protocol](tests/lsp.rs) and the library's `tests/ide` in a real extension host.
* **Docs and agents are partial.** `KScript.Docs` generates CLI, template, directive, package, methods, errors, playground and project pages, with nine translation directories. Native Markdown and the in-flight static site cover selected guides. kscript/mcp exposes a read-only catalogue over stdio. The original `DocsTools.cs` offers search_docs, read_doc, lookup, list_make_commands, check_code, format_code, convert_code and run_code. Start with read-only metadata and use [transcript tests](tests/mcp.rs). Keep execution behind independent permissions.

## Original documentation inventory

Every stem below identifies a Markdown file in [the pinned docs](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38/docs). Columns are independent inventories of 52 chapters and 77 method guides. The destination is the nearest owner or backlog, with status given above. This does not claim translated pages or method-by-method parity.

| Destination | docs/ | docs/methods/ |
| --- | --- | --- |
| [Install](docs/install.md), build and project lifecycle | getting-started, install, upgrading, compile, projects, environments, shell, timings | config, logger |
| [Language](docs/language.md), calls and errors | language, code-format, errors, handling-errors, extending, standards, formatting | any, bool, error, fn, type |
| [Values](src/values.rs), native libraries and gaps | types, text, numbers, dates, money | base64, card, cidr, color, csv, currency, date, date_format, domain, duration, hex, iban, ip, key, locale, mime, money, money-list, number, phone, random_generator, regex, semver, semver-list, slash_path, string, timezone, url |
| Collections and algorithms | lists, sequences, sets, shapes, graphs, grids | graph, list, map, sequence, set |
| Application and identity libraries | auth, components, http, web | http_response, password, password_hash, rate_limit, response, session, socket, socket_client, users |
| Persistence, jobs and operational tools | cache, data, queues, redis, scheduling, search, storage | batch, bucket, cache, chain, cron, database, file, formatted_file, grouped_query, job, model, query, queue, record, search_index, search_query, storage |
| Optional application features | ai, desktop, documents, mail, stylesheets | chat, document, latex, loopback_json_connection, loopback_json_stream, markdown, progress_bar |
| [Editor and agents](docs/llm.md), testing, governance and migration | agents, contributing, convert, debugging, editor, language-server, language-test-plan, mcp, roadmap, testing | fake_llm, fake_mail, fake_queue, page_visit |

## Verification and delivery backlog

`KScriptApp` and `KScriptLean` have different build boundaries from [native profiles](tests/profiles.rs). Inspect [distribution](tools/dist.py), [installer smoke](tests/installer/smoke.py), [CI](.github/workflows/ci.yml) and [release](.github/workflows/release.yml) for Linux, macOS and Windows x64 and ARM64. Verify each archive separately, including omitted tools, upgrade, rollback and offline operation. The optional registry verifier and default installer checksum have different trust models. Compare cold and warm time, RSS, throughput, latency and size against Go and PHP using [measured workloads](docs/performance-2026-12-16.md). Recheck [budgets](tools/performance.py) after runtime changes.

`KScript.Tests`, `KScript.Language.Tests` and `KScript.Fuzz` include runtime, browser, editor and HTTP/JSON corpus coverage. [Reference checks](docs/status.md) describe 2,017 inventory files, 92 C#-only checks in 13 suites, 16 adapted scripts, integer-math and seven rejection mappings. Preserve that distinction. Add native malformed-input and recovery cases before relying on equivalence. The [historical ledger](tests/compatibility/ledger.json) records selected comparisons only.

| Priority | Independently testable exit |
| --- | --- |
| P0 | Resolve and invoke one entry consistently. Compare stdout, status, selected imports, diagnostics and denied grants across CLI, VM, standalone and debugger. Generate a locked project, run its tests and build it from a fresh directory. |
| P0 | Generate and exercise an authenticated CRUD application with migrations and rollback. Extend the library's notebook, identity, storage and webstack fixtures. Prove account isolation after identity-store replacement, guest versus invalid bearer handling, no unauthorized writes, CSRF rejection and escaped render output. |
| P1 | Build template listing, dry-run and override tests, then reuse metadata for snippets, import fixes, documentation, CLI help and agent lookup. Verify completion edits in a trusted and an untrusted workspace. |
| P1 | Exercise a worker crash, lease expiry, duplicate delivery, failed-job inspection and schedule overlap. Run route export, OpenAPI and client round trips. Verify deployment plans with an isolated fake executable and no external effects. |
| P2 | Port representative samples for mail, cache, storage, search, realtime UI, documents, desktop and AI. Compare the original task-board, chat, data, queue-app, auth-app and team example behaviours using disposable data. Add cross-platform release and performance evidence per workload. |

To refresh the counts, use `git -C ../kscript ls-tree -r --name-only 6e7ff412` and read blobs with `git -C ../kscript show 6e7ff412:PATH`. Compare every CliCommand name, guide stem, template filename and project name against the tables. Compare each library manifest's name and the two extension manifests independently. Run `python3 -B tools/check.py` to verify the local links and code fences in this inventory, plus the shared CI and release catalogue pin.
