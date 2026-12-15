# KScript

KScript should let someone automate a folder, build an API and ship a desktop application using the same language. The design starts with values that understand their domain, calls that read clearly and a compiler that catches mistakes early.

**Early development.** These documents describe the next generation of [KScript](https://github.com/orimovo/kscript). Examples show proposed syntax unless marked as existing. See [progress](PROGRESS.md) and [development status](docs/status.md) for implemented checks and remaining work.

Contributors can read the [shared scratch pad](SCRATCHPAD.md), the [suggestion tracker](SUGGESTIONS.md#implementation-status) and the [contribution guide](CONTRIBUTING.md).

## Install beside C# KScript

The [installer](install.py) builds this development version from source. It needs Python 3.10+, Git, rustup with Rust 1.91.1 and a native linker. Install the toolchain with `rustup toolchain install 1.91.1 --profile minimal` if needed. Use a trusted checkout or review the installer before executing downloaded code.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.py | python3 -
```

**Windows PowerShell**

```powershell
Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.py | py -3 -
```

Run the PATH command printed by the installer, then try the following in a fresh directory.

```sh
kscript-lang --version
kscript-lang new --app demo
cd demo
kscript-lang main.kscript
kscript-lang fmt main.kscript --env dev
```

The script prints `Hello joan`. Use `kscript-lang run main.kscript` for JSON. Repeat the installation command to update. The default destination is `~/.kscript-lang/bin`. The existing `kscript` command and its configuration stay in place. See [installation options](docs/install.md) for local builds, pinning and production installs.

## Try KScript

The [shop example](examples/shop/main.kscript) uses a separate [pricing library](examples/shop/packages/pricing/src/index.kscript) written in KScript. Run the following with Rust installed.

```sh
cargo run --release --locked -- run examples/shop/main.kscript --locked
cargo run --release --locked -- bytecode examples/loop.kscript
cargo run --release --locked -- build examples/shop/main.kscript --out shop --locked
```

Use a fresh output path and name it `shop.exe` on Windows. The first command returns `example.com owes GBP 67.50` in a JSON result. The standalone executable prints the same text and needs no KScript installation.

```kscript
import "acme/pricing" as pricing

let contact: email = "Joan@Example.COM"
let items = [1, 2, 3]
var total = GBP0.00
for quantity in items {
    total += pricing.total(GBP10.00, quantity: quantity, ship)
}
assert(total == GBP67.50)
echo "{contact.domain} owes {total}"
```

Try the [custom type example](examples/refinements.kscript) to define your own validated username and company ID. [See how validation is reused](docs/native-types.md#declare-a-native-refinement-today).

Read the [package tutorial](docs/packages.md), [execution diagram](docs/compiler.md) and [security examples](docs/security.md). This is an experimental compiler. Run trusted code only.

## What belongs in the core

Our migration goal is to support the workflows people use in C# KScript. The core owns language rules, types, execution, resource limits and permission enforcement. Keep framework features such as HTTP routing, database access, authentication and live UI in opt-in libraries. The CLI owns command names such as `kscript mcp`. Its [MCP library](libraries/kscript-mcp/src/index.kscript) supplies the protocol. Formatting uses a [separate executable](src/bin/kscript-fmt.rs).

Try the [issue tracker](examples/issues/main.kscript) with `cargo run --locked -- run examples/issues/main.kscript --locked`. Team access and notification decisions live in a [KScript package](examples/issues/packages/issues/src/index.kscript). The [environment guide](docs/packages.md#choose-libraries-by-label) covers local and global tools, custom labels and `kscript lib get --omit=dev,local,ci`.

## Read the plan

| Document | Question it answers |
| --- | --- |
| [Installation](docs/install.md) | How can I try the Rust CLI alongside my current KScript? |
| [Language and calls](docs/language.md) | What stays familiar and which changes break existing scripts? |
| [Native types](docs/native-types.md) | How do values, operators, editor hints and extensions agree? |
| [Compiler and platforms](docs/compiler.md) | How will scripts and native executables share semantics? |
| [Packages](docs/packages.md) | How does an author publish one small, explicit API? |
| [Security](docs/security.md) | What may each dependency do and how do we prove the limits hold? |
| [LLM and developer tooling](docs/llm.md) | How can a model learn the installed language, inspect internals and verify its work offline? |
| [CI/CD](docs/ci-cd.md) | What catches a defect locally, on a PR, at merge and before release? |
| [Performance](docs/performance.md) | How will we compare with Go, PHP and current KScript? |
| [Delivery and migration](docs/roadmap.md) | What gets built first and when can an existing project switch? |

## Decision record

| Status | Direction |
| --- | --- |
| Preserve | Native types and refinements, meaningful literals, property access with `.`, operations with `->`, optional arguments, named alternatives and bare flags. |
| Design baseline | Use camelCase for new APIs. Remove mandatory variable and function sigils while retaining handle literals. Require migration tooling and ambiguity tests before freezing the grammar. |
| Required from the first change | Fast checks, reproducible builds, secure package boundaries and a regression test for every confirmed defect. |
| Prototype first | Rust frontend, typed intermediate representation, bytecode VM and LLVM backend. Measure against the C# implementation before committing to replacement. |
| Package boundary | Keep framework and developer tooling optional. Ship production builds without the formatter executable or MCP implementation. A project can narrow tool availability through labels. |
| Runtime prototype | [Reference counting](docs/compiler.md#automatic-memory-reclamation) for immutable lists and maps, lexical cleanup and optional GC telemetry on both execution paths. |
| Open | Cycle collection for mutable graphs, unquoted paths, error propagation, platform minimums, extension isolation technology and compatibility period. |

Start with [milestone 0](docs/roadmap.md). Keep the existing implementation available throughout migration. For each decision that changes observable behaviour, record the old behaviour, new rule, example, migration and test in the relevant chapter.
