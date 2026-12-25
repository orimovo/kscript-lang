# Development status

[Roadmap](roadmap.md) · [Design](../README.md)

## Checks

Run `python3 -B tools/check.py` from the repository root with Python 3.10 or newer. It checks local Markdown file links, fenced JSON, chapter indexing, fixture inventory and negative tests offline. Run `actionlint` for workflow validation.

The compatibility baseline uses [original KScript 6e7ff412](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38) and .NET SDK 11.0.100. Build that revision separately with `dotnet build KScriptApp -c Release`. From this repository run the following with the path to that build.

```sh
python3 -B tools/compatibility.py ../reference
python3 -B tools/check.py --reference ../reference/KScriptApp/bin/Release/net11.0/KScript
```

| Legacy fixture | Expected result | Migration target |
| --- | --- | --- |
| email | Domain normalised to example.com | Preserve |
| flags | One named alternative and negated flag produce silent | Preserve binding, remove sigils |
| conflict | Exit 3 and argument diagnostic at line 4 column 27 | Preserve rejection, remap spans |

The CI workflow aggregates the quick, platform and [performance](performance.md) jobs. The Rust tests target hosted Linux, macOS and Windows. Run `python3 -B tools/performance.py` on Linux x64 to reproduce the release checks. Branch protection, full feature inventory, broader architecture coverage, per-platform baselines and release signing remain outstanding.

### Reference inventory and migration

The [inventory](../tests/compatibility/inventory.json) covers 2,017 selected files in 11 groups. It includes 579 sample scripts. The two test projects contain 487 C# files and 45 KScript files. The [ledger](../tests/compatibility/ledger.json) records preserved, changed, deferred and unsupported cases. CI checks the Git pin and hashes the selected files before building C#. A local archive provides no Git identity, so the verifier compares its file groups by digest. The three fixtures above still run separately. To compare the [adapted scripts](../examples/compatibility/cases.json), build the original and run these commands from the new checkout on Linux.

```sh
cargo build --locked --release
python3 -B tools/check.py --reference ../reference/KScriptApp/bin/Release/net11.0/KScript \
  --reference-tree ../reference --kscript target/release/kscript
```

The [comparison runner](../tools/parity.py) checks the pinned inventory before executing the selected scripts. Thirteen unmodified suites run 92 tests in C# alone. The three-way comparison checks 12 adaptations from the tour and ten language suites, four method-guide examples and the [integer library](../examples/mathlib/README.md). Every success must print the expected text including the final newline on C#, the VM and the standalone program. Seven failures have explicit mappings. Invalid types and conflicting arguments can fail during compilation. Runtime assertions must fail on both execution paths.

Each entry in the [manifest](../examples/compatibility/cases.json) identifies its upstream source. The original-dialect scripts extract inputs and functions and replace the C# test harness with print statements. The migrated versions remove sigils, use camelCase and explicit declarations and preserve the checked results. The tour starts its running total at `0.0` because the accumulator receives fractional values. Run `kscript examples/compatibility/tour.kscript` from this checkout to try it. Partial extracts do not establish suite-wide parity.

## Milestone 1 prototype

With rustup installed, the repository pins Rust 1.91.1. Run the same checks as CI.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked
# Service tests need the catalogue named by catalogue.json. An older developer
# install fails them.
python3 -B tools/catalogue.py fetch --output target
export KSCRIPT_CATALOG="$PWD/target/kscript-libraries-v1.json"
cargo test --locked --features host,lsp,mcp,fmt,debug,ide,fast-build --bins --tests
cargo test --locked --features fmt --test it formatter::
cargo run --locked -- check examples/copy.kscript --json
cargo run --locked -- explain examples/copy.kscript
cargo run --locked -- complete examples/copy.kscript 32
cargo run --locked -- context
```

The [language example](../examples/language.kscript) exercises functions, recursion, maps, lists, native values, interpolation and one-of groups. Programs support `let`, `var`, literal and pure-expression `const` declarations, typed parameters and results, optional arguments and defaults, list types, unions, arithmetic, short-circuit operators, conditionals, collection and range loops, `break`, `continue`, `return`, `echo` and `assert`. Functions use local scopes. There are no closures or mutable global captures.

| Command | Current behaviour |
| --- | --- |
| `run FILE [WORDS]` | Resolve and compile, then execute the in-memory instruction stream. The words go to the script's [`main`](language.md#script-arguments) |
| `run FILE --gc-stats` | Report list and map lifetimes on success and checked runtime failures. [Collection guide](compiler.md#automatic-memory-reclamation) |
| `check FILE` | Parse and check every reachable module without executing it, and [list every mistake](formatting.md#find-mistakes). Dynamically resolved operations still require runtime checks. |
| `build FILE --out PATH` | Generate direct Rust functions, then invoke rustc on this host. Choose a fresh output path. |
| `bytecode FILE` | Show the instructions, source ranges, call layouts and string pool. Treat this output as source code for privacy. |
| `emit-rust FILE` | Inspect generated Rust without invoking the toolchain |
| `describe FILE`, `explain FILE`, `tree FILE` | Inspect symbols or the module graph. `describe` without a file returns the catalogue. |
| `complete FILE OFFSET` | Suggest fields, methods, exports and arguments. Simple receivers follow parameters, prior locals, branches and shadowing. General expression inference remains open. |
| `fmt [--check] [PATH]` | [Format files in place](formatting.md) with the separately installed `kscript-fmt` executable. Not in prod. |
| `css [PATH] --out DIR --var name=value` | Dispatch the separately installed `kscript-css` executable to compile [`.ks.css` and `.ks.scss`](language.md#stylesheets-kscript-css). Not in prod. |
| `mcp --env dev` | Serve the docs, checks and runs to assistants with the optional [MCP library](mcp.md). |
| `make app DIR`, `lib get --omit=local` | Generate an app with labelled tools or select libraries for this directory. See [package profiles](packages.md#choose-libraries-by-label). |
| `env FILE`, `env FILE --env staging` | List the environments, the one that runs and why, and [where each setting comes from](settings.md#see-every-setting). |
| `make route Status`, `make env Staging` | Generate a [standalone route or a deployment target](scaffolding.md#generate-routes-and-environments). |
| `deploy --list`, `deploy --env staging --plan`, `deploy --lock` | Inspect [registered environments](packages.md#environment-and-deployment-commands), preview one target or lock the command inputs. |
| `tree FILE --why NAME` | Verify the graph lock and show a shortest path to a package. |
| `make lib NAME DIR`, `lock FILE` | Create a source library or deliberately refresh its consumer’s dependency lock |
| `bench FILE` | One warmup and nine executions of the same compiled VM program, with output checks |

Direct invocation of a `.kscript` file prints plain output. Append `--json` for structured results ([output](language.md#output)). Explicit subcommands such as `run` use JSON. Exit codes are 0 for success, 2 for invocation or input errors and 3 for diagnostics. A `main` that returns `int` [chooses its own](language.md#exit-code). Spans use zero-based UTF-8 bytes with exclusive ends. `describe` and the read-only `mcp` stdio resource `kscript://language/calls` share catalogue metadata. Run `cargo run --locked --` before a command when developing from source. A trailing `--locked` on KScript execution requires the application's lock. The Cargo option applies to the Rust toolchain dependencies.

User-defined [native refinements](native-types.md#declare-a-native-refinement-today) support integer, handle and string bases. Use `describe FILE` to inspect their canonical rules. The [example](../examples/refinements.kscript) and [tests](../tests/refinements.rs) cover literal folding, dynamic inputs, reuse and transformations.

### Native email fixture

Run `cargo run --locked -- run examples/email.kscript`. A typed email binding supports the local and domain properties. Conversion trims surrounding whitespace and lowercases the domain. Formatting preserves the original literal. Property completion and the offline catalogue expose the same fields. This covers ASCII only. Internationalised and punycode domains receive an explicit unsupported diagnostic pending IDNA parity. This example runs on both general backends.

## Milestone 2 copy experiment

```sh
cargo run --locked -- run examples/copy.kscript --read ./input --write ./new-output --timeout-ms 5000 --audit
cargo test --locked --test it copy::
```

Use a trusted, stationary input directory and a fresh output path under an existing trusted parent. These paths are explicit host grants. The only executable filesystem operation is `folder->copy(to: destination, recursive)` with optional recursion and no overwrite. A literal destination or overwrite request fails at lowering. The CLI checks a versioned single-instruction program before dispatch. The native experiment uses `emit-rust` to generate a standalone Rust source string in the JSON result and the integration test compiles it with rustc. Both call the same host implementation.

The host rejects existing destinations, nested output, special files and links encountered during traversal. It limits each operation to 10,000 entries, 64 MiB of data and 64 directory levels below the root. Cleanup follows a traversal failure. Only contents are copied. Permissions and timestamps are not preserved.

**Trust boundary.** The prototype uses path-based checks. It cannot isolate adversarial filesystem changes, concurrent writers or untrusted package code. Use disposable fixtures only. `--audit` emits one redacted event to stderr. `--timeout-ms 0` cancels immediately. While copying, the host checks the deadline at traversal boundaries and every 64 KiB. A blocked OS call can exceed its deadline. A handle-based broker, direct LLVM evaluation and broader platform tests remain outstanding.

## Unsigned preview rehearsal

```sh
cargo build --locked --release --no-default-features
python3 -B tools/preview.py --out target/preview
python3 -B tools/preview.py --verify target/preview
```

Choose a fresh output directory. The [rehearsal](../tools/preview.py) constructs the same ZIP twice from identical local inputs, checks the complete byte stream and checksum, then runs the packaged CLI against an email script in a fresh directory. It rejects extras, replaced checksums, MCP-enabled builds and formatter dispatch. Verification requires the trusted local inputs. Independent build reproducibility, signing and release rollback are future gates. The [prebuilt installer](install.md) uses separately verified platform ZIPs.

## Migration size check

`python3 -B tools/conciseness.py --check --report target/conciseness.md` compares migrated application source with the original at the [pinned C# revision](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38). It reads files without running them. CI runs it. A pair fails above 110% of the original's characters. Exit 1 is an over-limit pair, exit 2 incomplete inputs. The report lists every measured file, the budget, remedies and unmatched native files. An unmatched file never counts as a pass. All 21 pairs fit the limit; the largest ratio is 108.9%.

For the full inventory add `--reference-tree ../reference --libraries ../kscript-libraries`. Behaviour is compared separately by `tools/check.py --reference …` and [`examples/compatibility/framework/check.py`](../examples/compatibility/framework/check.py). Per-pair detail: [COMPARISON.md](../examples/compatibility/COMPARISON.md).

| Open | Needed |
| --- | --- |
| 564 of 579 sample scripts have no native pair | Extract and pair, or record as out of scope |
| Markdown renderer | Compare rejected links and unsupported constructs |
| Issue policy and shop | Equivalent fixtures with the same inputs, denials and outputs |
| Browser authentication, notes, live components | Full comparisons including ownership, failed requests and rendered output |

## Site migration gates

Keep the original Outcoded and KScript sites on their current runtime. The 16 December preflight rejected all 82 scripts from two saved snapshots unchanged (0 of 58 and 0 of 24 accepted) and two synthetic router patterns (`:rest*`, `ANY`) fail with `KS_THROW`. With `catalog/297.1` a final `:rest*` segment matches and `ANY` still fails.

```sh
python3 -B tests/compatibility/migration.py --kscript target/release/kscript
python3 -B -m unittest discover -s tools -p test_site_parity.py
python3 -B tools/site_parity.py --kscript target/release/kscript /path/to/site   # private snapshot, exit 1 = blockers, 2 = incomplete
```

The [scanner](../tools/site_parity.py) only invokes `check` and prints aggregate counts. Run it on stationary snapshots with no credentials, outside public CI. A switch needs each row below on the intended release and target.

| Gate | Evidence |
| --- | --- |
| Language | Typed rules on the VM and standalone, including rejected inputs and diagnostics. Source length within the [size check](#migration-size-check) |
| Compiler independence | Production CLI size and [linkage checks](ci-cd.md#library-and-executable-boundaries). Site names and policy stay in libraries |
| Packages | Review each lock and [host grant](security.md). Swap one provider on disposable inputs and retest denial and recovery |
| Tooling | Clean rebuild with the supported CLI. Routes, validation, views, tests, editor navigation |
| Applications | [Representative suites](ci-cd.md) plus old and new comparisons on synthetic accounts, databases and sessions: status, headers, redirects, body, writes |
| Performance | [Benchmarks](performance.md) on an isolated host with real reads and writes |
| Production | Rehearse behind a [private listener and HTTPS proxy](security.md#serving-http), restore a backup, roll back schema and application together. A separate deployment decision |

## C# parity map

Keep the original production sites running. The [migration preflight](#site-migration-gates) rejected 82 unchanged scripts across two saved source snapshots. Passing the synthetic fixtures establishes the tested workflows only. Before switching, run the actual ports with synthetic data, compare the account and component flows in a browser, rehearse recovery, and verify target builds and current performance. No full C# application corpus or production traffic has been replayed.

Verified against the pinned inventory in [`tests/compatibility/inventory.json`](../tests/compatibility/inventory.json). "Still open" is what no native test covers.

The comparisons below are pinned to their original commits. Use this table for the current disposition. A working-tree check is distinct from a published release.

| Area | Native verification | Still open |
| --- | --- | --- |
| Entry point | [Discovery](../tests/discovery.rs), [compiler checks](../tests/entry.rs) and debugger coverage for the root function, top-level setup, imports and denied repeats. [Typed arguments, exit codes and uncaught errors](../tests/script_arguments.rs) on the VM and in built programs | Configurable entry function |
| Generation | [38 checked templates](../tests/make.rs) including guards and middleware, dry runs, batch generation, project overrides and [four working starters](../tests/projects.rs) | Interactive CLI wizard, project-wide template packs and automatic route registration |
| Application code | [Source audit](#migration-size-check) measures 21 pairs with a 110% ceiling. [Typed blocks](../tests/typed_blocks.rs) call a library export with the usual argument checks. | Remaining samples, exact large integers, equivalent whole-site behaviour and measured cost of shared helpers |
| Host access | [Local package delegations](../tests/package_authority.rs) cover six operation groups, lock drift and denied transitive calls. [HTTP serving](security.md#serving-http) starts on loopback without a certificate. | Per-package runtime resources, separate provider operations and externally audited deployment policies |
| Tooling | [Test filter](../tests/test_runner.rs), [CLI updates and uninstall](install.md) and [first app](guide.md) | Earlier preview releases do not include every command |
| Publishing | [Static documentation from native components](../site/README.md), locked graph, tested rendering, original theme and local search | Translation coverage and production cutover |
| Coding agents | [Project guides](llm.md#generate-a-project-guide), entry and package exports, generated command and type references, preview and CI drift checks | Automatic refresh and route or call graphs |
| Editor | [Project navigation](llm.md#connect-an-ide) in extension 0.4.1 and the preview host adds trusted folder selection, closed-file definitions, references and checked renames. Tests exercise unsaved buffers, imports, changed locks and trust loss. 0.4.0 covered the original 23 commands, snippets, importer, Docs and Make in the packaged extension. | Argument-specific suggestions, automatic import fixes, field and extension-method renames, background indexing, full GUI and debugger acceptance |
| Identity and data | [Authenticated notebook](https://github.com/orimovo/kscript-libraries/tree/7850ce6/examples/notebook) covers ownership, CRUD, rollback, SQLite and PostgreSQL. [Browser accounts](https://github.com/orimovo/kscript-libraries/tree/a410017/examples/browser-auth) cover guest sessions, cookie rotation, CSRF, revocation, password changes and one-time recovery with a private mail outbox. | Single-command auth starter, migration of guest data, account verification, passkeys, external email and proxy acceptance, additional database engines |
| Pages | [Scoped updates](https://github.com/orimovo/kscript-libraries/tree/a410017/libraries/kscript-live) preserve parent and sibling inputs without JavaScript in Linux Chromium. Includes stale revision, competing writes, session and CSRF checks on the VM and standalone. | Push updates, wider browser coverage, discovery and the complete original application component set |
| Routing | [Typed middleware](https://github.com/orimovo/kscript-libraries/tree/e57a134/libraries/kscript-middleware) checks global, group and resource policies. [OpenAPI 3.0.3](https://github.com/orimovo/kscript-libraries/tree/7850ce6/libraries/kscript-openapi) supports route listing and an HTTP round trip with 22 rejection cases. | Wildcard methods, richer schemas, automatic extraction, YAML contract output and command integration |
| Integrated application | [Reading list](https://github.com/orimovo/kscript-libraries/tree/e57a134/examples/fullstack) covers two private accounts, typed records, translated HTML, JSON, persistent work and replacing a component with another local package. [Live counters](https://github.com/orimovo/kscript-libraries/blob/e57a134/tests/webstack-site.kscript) use a four-line controller and an application model. | The tests simulate the browser proxy. The counter model assumes a disposable single-cookie fixture. Full application performance and deployment rehearsals remain open. |
| Queues | [Managed polling and interval scheduling](https://github.com/orimovo/kscript-libraries/blob/a410017/tests/workers.py), durable stop and resume, cooperative shutdown, retries and retained failures. [Lease recovery](https://github.com/orimovo/kscript-libraries/blob/7850ce6/tests/queue_ops.py) covers crashes, concurrency and overlapping ticks. | Process supervision, batches, cron syntax, automatic discovery and CLI controls |
| Content and storage | [Markdown, styles, search, cache and disk tests](https://github.com/orimovo/kscript-libraries/blob/7850ce6/tests/portable.py) include expiry, tags and refused disk operations | Markdown and CSS subsets, bounded in-memory search and cache, entry-owned text IO. Missing distributed backends, buckets and signed downloads |
| Mail and AI | [Mail](https://github.com/orimovo/kscript-libraries/tree/7850ce6/libraries/kscript-mail) supports composition, a fake, queueing and JSON submission. [Chat](https://github.com/orimovo/kscript-libraries/tree/7850ce6/libraries/kscript-ai) has a fake and two non-streaming protocols. | Tested on private HTTP fixtures. External delivery, slow inference, tool calls and streaming remain unverified or unsupported |
| Service boundary | [Provider grants](https://github.com/orimovo/kscript-libraries/tree/7850ce6/services) restrict databases and outbound origins. Isolated deployment and rollback tests passed. | A trusted wrapper can call every operation enabled on its provider. Use separate providers for separate trust boundaries. No live rollout was attempted |
| HTTPS | [Tested certificate failures](security.md#https-and-certificate-failures) include an untrusted issuer, mismatched IP address, expired leaf and future validity period. The service also exercises a successful POST to a trusted test endpoint. | Public ingress requires a TLS proxy. Live renewal, revocation enforcement, target-specific network policy and operational rate limits are open. |

### Verification backlog

| Priority | Independently testable exit |
| --- | --- |
| P0 | Resolve and invoke one entry consistently. Compare stdout, status, selected imports, diagnostics and denied grants across CLI, VM, standalone and debugger. Generate a locked project, run its tests and build it from a fresh directory. |
| P0 | Generate and exercise an authenticated CRUD application with migrations and rollback. Extend the library's notebook, identity, storage and webstack fixtures. Prove account isolation after identity-store replacement, guest versus invalid bearer handling, no unauthorized writes, CSRF rejection and escaped render output. |
| P1 | Build template listing, dry-run and override tests, then reuse metadata for snippets, import fixes, documentation, CLI help and agent lookup. Verify completion edits in a trusted and an untrusted workspace. |
| P1 | Exercise a worker crash, lease expiry, duplicate delivery, failed-job inspection and schedule overlap. Run route export, OpenAPI and client round trips. Verify deployment plans with an isolated fake executable and no external effects. |
| P2 | Port representative samples for mail, cache, storage, search, realtime UI, documents, desktop and AI. Compare the original task-board, chat, data, queue-app, auth-app and team example behaviours using disposable data. Add cross-platform release and performance evidence per workload. |
