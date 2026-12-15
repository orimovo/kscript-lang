# Development status

[Roadmap](roadmap.md) · [Design](../README.md)

## Milestone 0 in progress

Run `python3 -B tools/check.py` from the repository root with Python 3.10 or newer. It checks local Markdown file links, fenced JSON, chapter indexing, fixture inventory and negative tests offline. Run `actionlint` for workflow validation.

The compatibility baseline uses [original KScript 6e7ff412](https://github.com/orimovo/kscript/tree/6e7ff4127702ed66397373fea0394cd889768e38) and .NET SDK 11.0.100. Build that revision separately with `dotnet build KScriptApp -c Release`. From this repository run the following with the path to that build.

```sh
python3 -B tools/check.py --reference ../reference/KScriptApp/bin/Release/net11.0/KScript
```

| Legacy fixture | Expected result | Migration target |
| --- | --- | --- |
| email | Domain normalised to example.com | Preserve |
| flags | One named alternative and negated flag produce silent | Preserve binding, remove sigils |
| conflict | Exit 3 and argument diagnostic at line 4 column 27 | Preserve rejection, remap spans |

The CI workflow aggregates the quick, reference, platform and [performance](performance.md) jobs. The Rust tests target hosted Linux, macOS and Windows. Run `python3 -B tools/performance.py` on Linux x64 to reproduce the release checks. Branch protection, full feature inventory, broader architecture coverage, per-platform baselines and release automation remain outstanding.

## Milestone 1 prototype

With rustup installed, the repository pins Rust 1.91.1. Run the same checks as CI.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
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
| `fmt FILE`, `complete FILE OFFSET` | Return formatted text or basic field, method, export and argument completions. Partial editor support covers simple receivers and previous top-level declarations. |
| `new --lib NAME DIR`, `lock FILE` | Create a source library or deliberately refresh its consumer’s dependency lock |
| `bench FILE` | One warmup and nine executions of the same compiled VM program, with output checks |

The CLI emits JSON. Exit codes are 0 for success, 2 for invocation or input errors and 3 for diagnostics. Spans use zero-based UTF-8 bytes with exclusive ends. `describe` and the read-only `mcp` stdio resource `kscript://language/calls` share catalogue metadata. Run `cargo run --locked --` before a command when developing from source. A trailing `--locked` on KScript execution requires the application's lock. The Cargo option applies to the Rust toolchain dependencies.

User-defined [native refinements](native-types.md#declare-a-native-refinement-today) support integer, handle and string bases. Use `describe FILE` to inspect their canonical rules. The [example](../examples/refinements.kscript) and [tests](../tests/refinements.rs) cover literal folding, dynamic inputs, reuse and transformations.

## Milestone 2 copy experiment

```sh
cargo run --locked -- run examples/copy.kscript --read ./input --write ./new-output
cargo test --locked --test copy
```

Use a trusted, stationary input directory and a fresh output path under an existing trusted parent. These paths are explicit host grants. The only executable filesystem operation is `folder->copy(to: destination, recursive)` with optional recursion and no overwrite. A literal destination or overwrite request fails at lowering. The CLI checks a versioned single-instruction program before dispatch. The native experiment uses `emit-rust` to generate a standalone Rust source string in the JSON result and the integration test compiles it with rustc. Both call the same host implementation.

The host rejects existing destinations, nested output, special files and links encountered during traversal. It limits each operation to 10,000 entries, 64 MiB of data and 64 directory levels below the root. Cleanup follows a traversal failure. Only contents are copied. Permissions and timestamps are not preserved.

**Trust boundary.** The prototype uses path-based checks. It cannot isolate adversarial filesystem changes, concurrent writers or untrusted package code. Use disposable fixtures only. A handle-based broker, cancellation, audit events, direct LLVM lowering and performance comparisons are outstanding.


### Native email fixture

Run `cargo run --locked -- run examples/email.kscript`. A typed email binding supports the local and domain properties. Conversion trims surrounding whitespace and lowercases the domain. Formatting preserves the original literal. Property completion and the offline catalogue expose the same fields. This covers ASCII only. Internationalised and punycode domains receive an explicit unsupported diagnostic pending IDNA parity. This example runs on both general backends.

The pinned reference tree contains 579 KScript sample files and 532 C# files across the two test projects. These are inventory counts, not passing test counts. Start migration with the three fixtures above. Track invalid input and intentional differences alongside working examples.
