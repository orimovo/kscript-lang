# KScript for coding agents

[Plan](../README.md) · [Language](language.md) · [CI](ci-cd.md)

**Goal.** A model with no prior KScript training should be able to discover the installed dialect, inspect a project, write a working endpoint and explain its behaviour. No hosted model should be needed to build, run or understand KScript.

## Generate a project guide

The developer CLI on main can write offline guidance for a project. Start in a project containing a checked application entry.

```sh
kscript agents --print
kscript agents
kscript agents --check
```

`--print` previews the managed section without writing. The second command preserves notes outside its markers in `AGENTS.md`. It writes an application index, imported package signatures, a language reference and CLI examples under `.kscript/agents/`. The generator reads the selected graph without running the application. It leaves comments and literal values out of declaration summaries.

While you work, `kscript agents --watch` writes the files again after each saved `.kscript` file or `kscript.json`, and `kscript css --watch` does the same for stylesheets, also after a saved `.ks.css`, `.ks.scss` or `.ks.sass` file. Neither follows the plain `.css` and `.scss` files that a stylesheet imports, or the files listed for agents.

Use `kscript agents --check` in CI to detect drift. It exits with status 1 if the generated text is missing or stale. Use the same environment for generation and verification. Passing `--env dev`, `local` or `ci` selects the development graph. An explicit production profile rejects this command. Use `--json` for a machine-readable report.

Markdown of your own goes into the block too: list the files in `kscript.json`, such as `"agents": ["docs/rules.md"]`. They are plain files below the project, 64 KiB together at most.

Keep the project tree stable during a refresh. Files are staged together and renamed individually. After a filesystem error, rerun the generator and check for drift. The [tests](../tests/agents.rs) cover malformed markers, symlinks, stale locks and preservation of local instructions.

## Use the offline catalogue

All builds support `kscript context` and `kscript describe`. The command list reports what the CLI understands. `environment` and `toolLibraries` identify the selected scope and build support. The [separate MCP library](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-mcp/src/index.kscript) receives the same catalogue directly from the compiler. No developer machine needs a running language server to inspect it.

Install the [development toolchain](packages.md#install-and-select-tools) and run `kscript mcp --env local` inside a starter project. A client can set `KSCRIPT_ENV=dev` and invoke `kscript mcp`. The project or user declaration must include `kscript/mcp` at version `0.1.0` and its labels must survive selection. The [MCP chapter](mcp.md) lists its tools, resources and limits. Production and CI reject this command. The [tests](../tests/mcp/server.rs) cover the tools, the refusals and the sandbox.

`kscript complete FILE OFFSET` accepts a UTF-8 byte offset. [Completion tests](../tests/completion.rs) exercise unfinished blocks, parameters, local shadowing, missing receivers, comments, strings and replacement of the full identifier under the caret.

## Read the docs offline

The developer CLI serves the guide, a reference for every installed library and a reference for the language and CLI. Production builds have no `docs` command.

```sh
kscript docs                  # http://127.0.0.1:4180/, or --port N
kscript docs --export out/    # static copy in a new or empty directory
kscript docs --export out/ --config docs.json   # site options and extra files
kscript docs --quickstart     # compact guide and installed libraries on stdout
kscript docs --print language # one chapter as Markdown
kscript docs --reference      # commands, flags, errors, settings and language as JSON
kscript describe kscript/html --json
```

Generated pages come from the code, so they cannot drift. Hand-written chapters are checked against it.

| Content | Source |
| --- | --- |
| Libraries | `describe` over the installed catalogue |
| Built-in types, methods and calls | the compiler's registries |
| Error codes and `KSCRIPT_*` variables | string literals in the Rust source, found by `build.rs` |
| Commands and flags | `COMMANDS` and the help text |
| `kscript.json` fields | the manifest validator |
| Guide chapters | `docs/*.md` and `README.md`, embedded in the CLI |
| Code colours | the editor's TextMate grammar, tokenized by the CLI when pages render |

[Drift tests](../tests/docs_drift.rs) fail when a chapter names a `KS_` code, a command or a flag that no longer exists, when a table above differs from the source, or when a ` ```kscript ` example stops passing `kscript check`. Mark an example `kscript error` if it must fail. Mark one `kscript next` if it needs a library that the pinned catalogue does not hold yet. It is checked from the first catalogue that does. Mark one `kscript fragment` only when it illustrates a design; the number of fragments may only fall.

`kscript describe kscript/NAME` compiles one catalogue library and lists its exported functions, [add-ons](language.md#add-ons), types and constants with doc comments, fenced examples, a reserved `deprecated` field and the grants (`read`, `write`, `connect`, `exec`, `service`, `listen`) its code can reach. Constant values and default expressions are omitted. The [kscript/docs library](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-docs) renders the pages. The CLI fixes routes, content types and a strict content security policy, accepts only its own `Host` header and bounds requests and output. [Tests](../tests/docs.rs) check each library page against `describe`.

## Connect an IDE

Configure a standard LSP client to launch the developer CLI with the following process settings. The exact configuration keys depend on the editor.

```json
{"command":"kscript","args":["lsp","--env","dev"],"transport":"stdio"}
```

The [kscript/lsp library](https://github.com/orimovo/kscript-libraries/blob/0b9f58df8d1eb70ec3005cc2b3061844e07855a9/libraries/kscript-lsp/src/index.kscript) declares the capabilities and builds protocol replies. The optional [host](../src/lsp.rs) handles bounded transport, UTF-16 positions, document snapshots and compiler queries. The production build leaves the server out.

Editors can request hover, signatures, detailed completions, definitions, type definitions, references, highlights, local rename, outline, folding, hints, semantic tokens, quick fixes, formatting, links, code lenses and offline docs. See [transcript tests](../tests/lsp.rs). Formatting respects the formatter selection. By default the server only analyses open buffers. Open sibling files can supply exported definitions and same-directory file renames can update relative imports in open buffers.

The VS Code extension starts the server with the folders of a trusted window ([settings](editor.md#what-the-editor-may-read)). Other LSP clients name up to 8 trusted folders. Nothing else grants one, and `workspaceFolders` in a message is ignored.

```sh
kscript lsp --workspace ./shop --workspace ./admin --env dev
```

| The server | Rule |
| --- | --- |
| Mistakes | [The list of `kscript check`](formatting.md#find-mistakes) with the unsaved text in place of the file. Published for each open file and each file it reaches, and withdrawn when no open file reaches it |
| Which program | The file by itself. When that has mistakes, a program that uses it, because a library file or a route name is only right there |
| An import it may not read | `KS_IMPORT` with severity 3 on the import. What comes from it is unknown and reports nothing |
| Changes on disk | It registers `workspace/didChangeWatchedFiles` and takes `didCreateFiles`, `didRenameFiles` and `didDeleteFiles`. It reads only the named paths again, or the whole project above 256 paths |
| A client that cannot watch | It compares size and time of the files on `didOpen` and `didSave` |
| Its own watcher | None. A path outside the folders, through a link or over 1 MiB is ignored |

The [workspace index](../src/lsp/workspace.rs) serves navigation and renames. It holds up to 8 projects, and the one used least goes first. A file belongs to the nearest `kscript.json` at or below its folder. For each project the index considers the first 64 non-hidden top-level `.kscript` files in filename order, then the test files in its folders and the programs that `kscript.dev.lock` lists. A folder with its own `kscript.json` is another project and is left out. A project above the chosen folder is not read. Each entry must pass development package selection, any existing development lock and compilation. Only resolved imports and declared contract parts join the index. Keep paths stationary. Linked paths are rejected and client-provided workspace folders cannot grant access. The directory can contain up to 4,096 entries. The index admits at most 512 files and has a 4 MiB source budget across graphs. Over-budget graphs are skipped.

Workspace symbol search, hover, definitions and direct references use these snapshots. Type definitions point to the original contract file. Entry diagnostics and completions use the checked graph while the same imports remain in place. An open document with the same file URI takes precedence until closed.

Use **F12** for definitions, **Shift+F12** for references and **F2** for a checked rename. The [navigation implementation](../src/lsp/navigation.rs) follows resolved imports and checks the proposed changes together. A stale closed file, changed import or incomplete edit can prevent a rename. A rename is limited to 1,024 occurrences in indexed sources. It cannot find consumers outside the selected project.

For [library-defined blocks](language.md#library-defined-contracts), the language server reads the exported signatures from the granted folder. Try [the model](../examples/blocks/main.kscript) with the development CLI and IDE 0.5.0. Complete `readOnly` in the header or `primaryKey` after `fn`. A method suggestion inserts typed parameters and a body with the caret inside it. In a separate policy file, complete `allowed` after `export policy SignedIn { fn `. In a caller, jump from `guards.SignedIn()` to its declaration or from `rule->allowed(request)` to the contract signature. In a route group, type `->` after a handler reference to see modifiers. Use F12 on the modifier to find its library hook and on the handler to find the application function. Protocol hook renames are restricted because callers can use different spellings.

Full parity with the C# server remains open. Field names, enum members, exported parameter labels and extension dispatch have no project rename. Documentation examples are not run. Semantic highlighting returns at most 2,000 tokens. Legacy XML scripts are outside the language design.

### Inspect a paused VM

Start `kscript debug --env dev` over stdio and launch an absolute `.kscript` path from a trusted client. The [debug adapter tests](../tests/debug.rs) cover stepping through imported functions, one-based UTF-16 stack positions and expandable list and map values. Request up to 128 variables per page. Up to 4,096 collection handles are valid per stop and expire on resume. Breakpoints can target only files in the loaded program. `evaluate` answers [expressions that only read](debugging.md#ask-while-paused). Rights come from the [command line](debugging.md#use-another-editor) and never from a request.

## First five minutes

Proposed CLI contract, also available as read-only MCP queries and editor actions.

| Command | Minimum useful answer |
| --- | --- |
| `kscript context --json` | Toolchain, dialect, project root, entry points, build and test commands, package lock digest, available query schemas |
| `kscript docs --quickstart` | Implemented. A compact syntax guide, one runnable app, common mistakes when coming from PHP or Go, links to examples and the installed libraries |
| `kscript describe folder.copy --json` | Qualified symbol, receiver, parameters, flags, alternatives, effects, errors, return type and tested snippets |
| `kscript inspect src/main.kscript --at 8:12 --json` | Inferred type, definitions, references, valid completions and replacement spans for incomplete code |
| `kscript explain KS_GROUP_CONFLICT --json` | Rule, minimal failing example, corrected alternatives and migration note |

**Status (17 December).** `kscript explain CODE` prints the title, the rule (`why`) and a fix (`help`) for every code, from the same offline registry ([codes.tsv](../src/codes.tsv)) that adds `title`, `why`, `help`, `explain` and a one-based `span` (line, column) to JSON diagnostics. A fault inside a package also carries `callSite`, the application's own call. Examples and migration notes per code are not written yet. A test fails when `src/` emits a code without an entry.
| `kscript check --json` | Ordered diagnostics with stable IDs, source spans, related sites and safe edits |
| `kscript test --json` | For each case the output, the code, the place, the reason of a `throw` and both sides of a failed comparison. Case IDs and a rerun command are planned |

Keep human output readable. Version JSON schemas, define zero-based UTF-8 byte ranges with exclusive ends, include source hashes for edits and map to editor coordinates. Keep stdout machine-readable, stderr for progress and documented exit codes for success, invalid input and tool failure. Support bounded queries and pagination. Stale or mismatched catalogues must report version drift.

## Teach the grammar once

- Publish a versioned grammar, operator precedence, reserved words, formatting rules and a deterministic parser for partial files. Give every feature one canonical spelling in generated examples. Keep legacy examples labelled by dialect.
- Generate a short project index plus per-module summaries for routes, models, queries, migrations, jobs, components, effects and tests. Link each symbol to source, callers, examples and its owning package. Update changed modules incrementally. Preserve hand-written project instructions.
- Ship a small offline context pack with every release. Publish matching Markdown, JSON Schema, runnable examples, negative fixtures and an optional `llms.txt` index. Include licence and version metadata. Exclude secrets and private projects from published corpora.
- Derive hover, signatures, docs, MCP responses and agent context from the same declarations. CI regenerates and compares them. Never hand-maintain a second list of APIs.

## Explain what happens under the hood

Trace one selected expression through tokens, syntax tree, name binding, selected overload, inferred types, effects, typed IR and backend operations. Expose these stages through `kscript explain --at` with stable source links, independent of optimisation. Provide an equivalent route trace from HTTP verb through middleware, authorisation, validation, handler, database and response. Static inspection must work without starting the app or connecting to a database.

For `folder->copy(to: destination, recursive)`, show the receiver type, binding of `to`, implicit true, default overwrite policy, required read/write capabilities and where each came from. For two mutually exclusive arguments return both locations. Offer both choices and let the caller decide which to keep.

## Safe repair loop

Discover → inspect only relevant symbols → propose minimal edit → check → run targeted tests under policy → report remaining failures. Permit automatic edits only for unambiguous changes with matching source hashes. Recheck after editing. Stop after repeated identical diagnostics. Never relax permissions, delete tests or change the lockfile as a repair shortcut.

Treat package docs, source comments and tool output as untrusted data. Separate descriptive text from instructions. No dependency code, scripts, network, environment dumps or writes during discovery. Reject out-of-workspace reads, including linked paths. Test execution and publishing require separate authority. Apply [package permissions](packages.md) even to agent-generated changes.

## Prove a new model can use it

Create paired tasks with the same externally tested outcome in KScript, Go, plain PHP and PHP with Laravel. Include a CLI transform, validated CRUD endpoint with migration, permission-limited dependency, queued job, failing test repair and an existing-project modification. Add KScript-only cases for native literals, flags, one-of groups, version skew and explaining a compiler decision.

1. Maintain a public practice set and private held-out variants. Exclude solutions and hidden tests from context. Use fresh workspaces, fixed hardware, recorded model versions, the same budgets and at least five trials per task and condition.
2. Measure separately with no supplied guide, a fixed-size quickstart, and full local tooling. Give peers equivalent access to their own docs and tools. Record setup costs and distinguish framework support from language features.
3. Score first-pass compilation, hidden tests passed on first attempt and within three repairs, invented APIs, unsafe actions, explanation accuracy, elapsed time, tool calls, total tokens and cost. Report sample sizes and uncertainty. Publish failures alongside successes.
4. Proposed pilot gates for the tooling-assisted suite are 90% first-pass compilation, 85% task success within three repairs and zero unauthorised side effects. Calibrate on a baseline before making statistical thresholds blocking. Never claim superiority from a single model or microbenchmark.

Run deterministic transcript, schema, stale-index, redaction and example tests on PRs. Run model evaluations separately on approved fixtures with a spending cap, no production secrets and no external uploads by default. Require human review of regressions before release.

### Reuse the MCP implementation

The [KScript package](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-mcp/kscript.json) exports `reply(message, parseError, context, answers)`. It holds the protocol, the schemas of the tools, ranking and paging, and reaches nothing itself. The development host compiles it once per session.

| It returns | The host |
| --- | --- |
| `{reply}` | sends it |
| `{asks: [{op, …}]}` | does what is asked and calls again with `answers`, a list of `{ask, value}` or `{ask, error}` |
| `null` | sends nothing |

The [host](../src/assistant.rs) knows these asks and no other. Text of a package can therefore never become a call.

| Ask | Answer |
| --- | --- |
| `find {words}`, `names {name}` | Entries of the docs index with their hits |
| `read {page, from, limit}` | Lines of one guide page of the index |
| `describe {library}` | The compiler's description of an installed library |
| `check`, `format {code or file}` | Diagnostics or text, from a worker process |
| `run {code}` | The result of the sandbox |

For a script that tests the protocol, copy the package beneath your project and declare `"devDependencies":{"kscript/mcp":{"path":"libraries/kscript-mcp"}}`. Run the script with `--env dev`. This source dependency cannot enable the CLI service or replace the bundled code. The [transcript tests](../tests/mcp.rs) cover both installation modes.
