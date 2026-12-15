# KScript

KScript should let someone automate a folder, build an API and ship a desktop application using the same language. The design starts with values that understand their domain, calls that read clearly and a compiler that catches mistakes early.

**Early development.** These documents describe the next generation of [KScript](https://github.com/orimovo/kscript). Examples show proposed syntax unless marked as existing. See [progress](PROGRESS.md) and [development status](docs/status.md) for implemented checks and remaining work.

Contributors can read the [shared scratch pad](SCRATCHPAD.md), the [suggestion tracker](SUGGESTIONS.md#implementation-status) and the [contribution guide](CONTRIBUTING.md).

## Install KScript

Choose a [prebuilt release](https://github.com/orimovo/kscript-lang/releases) for Linux, macOS or Windows on x64 or ARM64. The commands below detect the platform, verify the native installer and install KScript with its VS Code extension. VS Code must already be installed. No Python, npm, Git or Rust is needed to install or run scripts.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.sh | sh -s -- --developer
```

**Windows PowerShell**

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.ps1))) -Developer
```

Omit `--developer` or `-Developer` to skip editor setup. Both developer options download the [latest stable libraries](https://github.com/orimovo/kscript-libraries/releases/latest). Use `--production` or `-Production` for the minimal CLI without those downloads.

See [catalogue 13.1](docs/install.md#try-the-calendar-csv-and-query-libraries) to try the new calendar, CSV and URL query packages. For native builds see [build sessions and static Linux executables](docs/compiler.md#native-build-sessions).

Run the PATH command printed by the installer, then try the following in a fresh directory.

```sh
kscript --version
kscript new --app demo
cd demo
kscript main.kscript
kscript fmt main.kscript --env dev
```

The script prints `Hello joan`. Use `kscript run main.kscript` for JSON. Repeat the installation command to update. The default location is `~/.kscript/bin`. See [installation options](docs/install.md) for custom locations and the minimal production CLI.

## Try KScript

Create a [server-rendered page](docs/packages.md#web-starter) with `kscript new --web site`. The [KScript libraries](https://github.com/orimovo/kscript-libraries) repository owns the HTTP and file APIs, HTML rendering, typed components, MCP and LSP protocols.

From this checkout, run `kscript examples/shop/main.kscript --locked` to try a [separate pricing library](examples/shop/packages/pricing/src/index.kscript). The result is `example.com owes GBP 67.50`.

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

KScript targets the same application workflows as the original implementation. The new language and packages can evolve independently of C# syntax. The core owns language rules, types, execution, resource limits and permission enforcement. Keep framework features such as HTTP routing, database access, authentication and live UI in opt-in libraries. The CLI owns command names such as `kscript mcp`. Its [MCP library](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-mcp/src/index.kscript) supplies the protocol. Formatting uses a [separate executable](src/bin/kscript-fmt.rs).

Try the [issue tracker](examples/issues/main.kscript) with `cargo run --locked -- run examples/issues/main.kscript --locked`. Team access and notification decisions live in a [KScript package](examples/issues/packages/issues/src/index.kscript). The [environment guide](docs/packages.md#choose-libraries-by-label) covers local and global tools, custom labels and `kscript lib get --omit=dev,local,ci`.

## Read the plan

| Document | Question it answers |
| --- | --- |
| [Installation](docs/install.md) | How do I install or update KScript? |
| [Language and calls](docs/language.md) | What stays familiar and which changes break existing scripts? |
| [Native types](docs/native-types.md) | How do values, operators, editor hints and extensions agree? |
| [Compiler and platforms](docs/compiler.md) | How will scripts and native executables share semantics? |
| [Packages](docs/packages.md) | How does an author publish one small, explicit API? |
| [Security](docs/security.md) | What may each dependency do and how do we prove the limits hold? |
| [LLM and developer tooling](docs/llm.md) | How can a model learn the installed language, inspect internals and verify its work offline? |
| [CI/CD](docs/ci-cd.md) | What catches a defect locally, on a PR, at merge and before release? |
| [Performance](docs/performance.md) | How will we compare with Go, PHP and current KScript? |
| [0.1.4 performance](docs/performance-0.1.4.md) | Which Linux workloads led Go on execution and memory, and when does Go build faster? |
| [Linux performance report](docs/performance-2026-12-15.md) | Where did 0.1.3 lead Go and PHP and which gaps remain? |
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
| Open | Cycle collection for mutable graphs, unquoted paths, error propagation, platform minimums, extension isolation technology. |

Start with [milestone 0](docs/roadmap.md). Keep the existing implementation available throughout migration. For each decision that changes observable behaviour, record the old behaviour, new rule, example, migration and test in the relevant chapter.
