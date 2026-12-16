# Development status

[Roadmap](roadmap.md) · [Design](../README.md)

## Milestone 0 in progress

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
# For service tests, point to a verified catalogue from a developer install.
export KSCRIPT_CATALOG="$HOME/.kscript/bin/kscript-libraries-v1.json"
cargo test --locked --features host,lsp,mcp,fmt,debug,ide --bin kscript --test catalogue --test commands --test connect --test process --test debug --test test_runner --test mcp --test formatter --test profiles --test lsp --test io --test cli
cargo test --locked --features fmt --test formatter
cargo run --locked -- check examples/copy.kscript --json
cargo run --locked -- explain examples/copy.kscript
cargo run --locked -- complete examples/copy.kscript 32
cargo run --locked -- context
```

The [language example](../examples/language.kscript) exercises functions, recursion, maps, lists, native values, interpolation and one-of groups. Programs support `let`, `var`, literal and pure-expression `const` declarations, typed parameters and results, optional arguments and defaults, list types, unions, arithmetic, short-circuit operators, conditionals, collection and range loops, `break`, `continue`, `return`, `echo` and `assert`. Functions use local scopes. There are no closures or mutable global captures.

| Command | Current behaviour |
| --- | --- |
| `run FILE` | Resolve and compile, then execute the in-memory instruction stream |
| `run FILE --gc-stats` | Report list and map lifetimes on success and checked runtime failures. [Collection guide](compiler.md#automatic-memory-reclamation) |
| `check FILE` | Parse and check every reachable module without executing it. Dynamically resolved operations still require runtime checks. |
| `build FILE --out PATH` | Generate direct Rust functions, then invoke rustc on this host. Choose a fresh output path. |
| `bytecode FILE` | Show the instructions, source ranges, call layouts and string pool. Treat this output as source code for privacy. |
| `emit-rust FILE` | Inspect generated Rust without invoking the toolchain |
| `describe FILE`, `explain FILE`, `tree FILE` | Inspect symbols or the module graph. `describe` without a file returns the catalogue. |
| `complete FILE OFFSET` | Suggest fields, methods, exports and arguments. Simple receivers follow parameters, prior locals, branches and shadowing. General expression inference remains open. |
| `fmt FILE --env ci` | Dispatch the separately installed `kscript-fmt` executable. Also available in dev and local environments. |
| `mcp --env dev` | Serve the offline catalogue with the optional [MCP library](llm.md#use-the-offline-catalogue). |
| `new --app DIR`, `lib get --omit=local` | Generate an app with labelled tools or select libraries for this directory. See [package profiles](packages.md#choose-libraries-by-label). |
| `make route Status`, `make env Staging` | Generate a [standalone route or a deployment target](scaffolding.md#generate-routes-and-environments). |
| `deploy --list`, `deploy --env staging --plan`, `deploy --lock` | Inspect [registered environments](packages.md#environment-and-deployment-commands), preview one target or lock the command inputs. |
| `tree FILE --why NAME` | Verify the graph lock and show a shortest path to a package. |
| `new --lib NAME DIR`, `lock FILE` | Create a source library or deliberately refresh its consumer’s dependency lock |
| `bench FILE` | One warmup and nine executions of the same compiled VM program, with output checks |

Direct invocation of a `.kscript` file prints plain output. Append `--json` for structured results. Explicit subcommands such as `run` use JSON. Exit codes are 0 for success, 2 for invocation or input errors and 3 for diagnostics. Spans use zero-based UTF-8 bytes with exclusive ends. `describe` and the read-only `mcp` stdio resource `kscript://language/calls` share catalogue metadata. Run `cargo run --locked --` before a command when developing from source. A trailing `--locked` on KScript execution requires the application's lock. The Cargo option applies to the Rust toolchain dependencies.

User-defined [native refinements](native-types.md#declare-a-native-refinement-today) support integer, handle and string bases. Use `describe FILE` to inspect their canonical rules. The [example](../examples/refinements.kscript) and [tests](../tests/refinements.rs) cover literal folding, dynamic inputs, reuse and transformations.

### Native email fixture

Run `cargo run --locked -- run examples/email.kscript`. A typed email binding supports the local and domain properties. Conversion trims surrounding whitespace and lowercases the domain. Formatting preserves the original literal. Property completion and the offline catalogue expose the same fields. This covers ASCII only. Internationalised and punycode domains receive an explicit unsupported diagnostic pending IDNA parity. This example runs on both general backends.

## Milestone 2 copy experiment

```sh
cargo run --locked -- run examples/copy.kscript --read ./input --write ./new-output --timeout-ms 5000 --audit
cargo test --locked --test copy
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

## Site migration check

Run `python3 -B tools/site_parity.py --kscript /absolute/path/to/kscript /path/to/site` against a separate checkout. The [checker](../tools/site_parity.py) parses scripts without running them and reports aggregate counts for rejected scripts, legacy views and service hints. Exit 1 means migration work remains. Exit 2 means the scan was incomplete. Exit 0 still requires behaviour tests for routes, identity, storage, workers, responses and deployment. Keep application data and scans private.
