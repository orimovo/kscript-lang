<p align="center">
  <a href="#install-kscript"><img src="docs/assets/kscript-logo.png" alt="KScript logo" width="128" height="128"></a>
</p>

<h1 align="center">KScript</h1>

<p align="center">
  <sub>A programming language by <a href="https://orimovo.co.uk/open-source/"><img src="docs/assets/orimovo.png" alt="" width="14" height="14" align="center"> Orimovo</a></sub>
</p>

<p align="center"><strong>Write a script. Give your data a type. Ship a standalone application.</strong></p>

<p align="center">
  <a href="https://github.com/orimovo/kscript-lang/actions/workflows/ci.yml"><img src="https://github.com/orimovo/kscript-lang/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/orimovo/kscript-lang/releases"><img src="https://img.shields.io/github/v/release/orimovo/kscript-lang?include_prereleases&amp;label=preview&amp;color=8A50FF" alt="Latest preview"></a>
  <a href="https://github.com/orimovo/kscript-libraries"><img src="https://img.shields.io/badge/kscript-libraries-245CFA" alt="KScript libraries"></a>
  <a href="docs/install.md"><img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-555" alt="macOS, Windows and Linux"></a>
</p>

<p align="center">
  <a href="#install-kscript">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#native-types">Native types</a> ·
  <a href="#editor-support">Editor support</a> ·
  <a href="#read-the-plan">Documentation</a> ·
  <a href="https://github.com/orimovo/kscript-lang/releases">Downloads</a>
</p>

---

KScript is a typed scripting language for command-line programs and web services. Run a source file directly or turn it into a single executable. The developer installation includes the compiler, runtime and editor tools. You can write, check, test and build applications without installing Rust.

Email addresses and money are native types. KScript validates the address, exposes its domain and keeps the currency when you multiply a price by a quantity.

```kscript
let contact: email = "Joan@Example.COM"
let price = GBP12.50
let seats = 3

echo "{contact.domain} owes {price * seats}"
```

Save this as `invoice.kscript` and run `kscript invoice.kscript`. It prints `example.com owes GBP37.50`.

> **Preview** · Use trusted projects and review the [current limitations](docs/status.md) before deployment.

## Install KScript

Choose your platform. The installer downloads verified, prebuilt executables for x64 or ARM64. The commands below also install the KScript extension into an existing VS Code installation.

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.sh | sh -s -- --developer
```

**Windows PowerShell**

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/install.ps1))) -Developer
```

Open a new terminal or use the activation command printed by the installer. For [FlowIDE](docs/install.md#flowide-desktop) or CLI-only development, omit the developer flag. Use `--production` or `-Production` for the smaller runtime CLI. See [installation options](docs/install.md) for custom roots, PATH, offline installs and library versions.

For [KScript 0.2.0](https://github.com/orimovo/kscript-lang/releases/tag/v0.2.0) with IDE 0.4.1 and all 43 preview libraries, append `--libraries-tag catalog/25.1` on Linux or macOS, or `-LibrariesTag catalog/25.1` on Windows. The default commands above select the stable library catalogue. See [the matching developer installation](docs/install.md#install-the-preview-toolkit).

### Update

Run `kscript update` to update your managed CLI in place. Preview 0.1.5 predates this command. Rerun the installer once to upgrade from 0.1.5 to 0.2.0. Later updates detect your installed profile automatically. See [update details](docs/install.md#update-kscript).

### Uninstall

Close editors and KScript processes, then run the script for your platform. It preserves projects and editor extensions. See [custom roots and PATH options](docs/install.md#uninstall-kscript).

**Linux and macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/orimovo/kscript-lang/main/uninstall.sh | sh
```

**Windows PowerShell**

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://raw.githubusercontent.com/orimovo/kscript-lang/main/uninstall.ps1)))
```

## Quick start

These commands use the main-branch developer CLI. The [project generators](docs/scaffolding.md) now use `kscript make app` and `kscript make lib`. The published 0.2.0 CLI predates this change.

```sh
kscript --help
kscript make app demo
cd demo
kscript lock main.kscript
kscript check main.kscript --locked
kscript main.kscript
kscript build main.kscript --out hello --locked
./hello
```

Both runs print `Hello joan`. In PowerShell, use `--out hello.exe` and run `.\hello.exe`. You can move the executable to a machine with the same target OS and processor architecture. It carries its own runtime.

To test the invoice calculation, save this as `invoice.test.kscript` in `demo` and run `kscript test`.

```kscript fragment
fn testInvoice() {
    assert(GBP12.50 * 3 == GBP37.50)
}
```

| I want to… | Command |
| --- | --- |
| Generate [offline agent guides](docs/llm.md#generate-a-project-guide) on main | `kscript agents` and `kscript agents --check` |
| See build options | `kscript help build` |
| Check a dependency lock | `kscript check main.kscript --locked` |
| Run tests in the current project | `kscript test` |
| Inspect project dependencies | `kscript lib list` |
| Find globally installed tools | `kscript lib list --global` |
| Get structured results for automation | `kscript check main.kscript --json` |

## Native types

Write a rule once and use it in function signatures. The compiler checks literal values and the runtime checks dynamic inputs. A validated company ID keeps the integer representation.

```kscript
type CompanyId with [int] {
    min: 1
}

fn label(company: CompanyId, owner: handle): string {
    return "{owner.name} at company {company}"
}

echo label(company: 42, owner: @Joan)
```

Explore [custom types](examples/refinements.kscript), [interfaces and functions](examples/language.kscript) and a [shop with an imported pricing library](examples/shop/main.kscript). From a checkout, run `kscript examples/shop/main.kscript --locked`.

## Libraries and web services

**KScript 0.2.0 preview.** The [authenticated notebook](https://github.com/orimovo/kscript-libraries/tree/e57a134d00c6f952b8e5a66006ee98a6a186a340/examples/notebook) uses [separate type declarations](docs/packages.md#exporting-library-contracts-from-separate-files), a [service grant](docs/security.md#optional-service-processes) and the optional provider from [catalogue 25.1](https://github.com/orimovo/kscript-libraries/releases/tag/catalog%2F25.1). The 0.1.5 compiler predates these APIs. On older compilers always use explicit labels when a boolean argument shares a name with a local variable, for example `authorize(permitted: permitted)`. A bare name could be interpreted as true. Rebuild affected applications with the corrected compiler.

[Source libraries](https://github.com/orimovo/kscript-libraries) supply HTTP, file access, HTML components, tests and other APIs. The application declares what it imports. The person running it grants access to specific paths, addresses or executables.

```sh
kscript make app site --web
cd site
kscript check web.kscript --locked
kscript run web.kscript --serve --read data --listen 127.0.0.1:8080 --locked
```

The development build on main also accepts `kscript serve --read data --port 8080 --locked`. A new `--api` or `--fullstack` project can run `kscript serve` with no extra flags. Both start a plain HTTP listener on the local machine. The default port is 8000. See [local and public HTTP](docs/security.md#serving-http).

Visit [localhost on port 8080](http://127.0.0.1:8080). The [web starter](docs/packages.md#web-starter) explains the routes and permissions. The [package guide](docs/packages.md#choose-libraries-by-label) covers dependency labels and omitting developer tools from deployment.

With the development CLI and matching catalogue, [choose a named environment](docs/packages.md#named-run-environments) with `kscript run --env test`. Preview it first with `kscript run --env test --plan`. Also try [text routes](docs/packages.md#text-routes) or [registered deployment targets](docs/packages.md#environment-and-deployment-commands). Both use [typed library blocks](docs/language.md#typed-blocks-from-libraries). The CLI can list targets and preview a plan offline.

Try `kscript examples/blocks/main.kscript` with a CLI built from this checkout. The [schema example](examples/blocks/main.kscript) defines fields and methods using a local module. Its loader calls `onLazyLoad` only when it retrieves an uncached row. The same [block protocol](docs/language.md#library-defined-contracts) lets [route groups](docs/packages.md#grouped-routes) share middleware and add a guard to a single route.

## Editor support

Open a `.kscript` file in a trusted VS Code workspace. Use **F12** for a definition, **F2** to rename a symbol, **Ctrl+F5** to run and **F5** to debug. The [extension](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-ide) includes an offline reference, signature help and a Testing view for `*.test.kscript` files.

With the matching preview CLI and extension 0.4.1, run **KScript: Select Project for Navigation** to include closed files in one trusted folder. Use **Shift+F12** to inspect references before renaming. Choose **Open files only** to end [project indexing](docs/llm.md#connect-an-ide).

For [FlowIDE desktop](docs/install.md#flowide-desktop), import the KScript VSIX from the library release. Type `f` inside a function to try the loop snippets. Use **KScript: Add Import** to choose a module or library.

Use `kscript ide install` to reinstall a registered extension. Other editors can start [the language server](docs/llm.md#connect-an-ide) with `kscript lsp --env dev`. The server analyses open buffers. Use **Check File** for a full project check.

## Contributing

Read the [contribution guide](CONTRIBUTING.md), [implementation progress](PROGRESS.md), [shared findings](SCRATCHPAD.md), [feature inventory](PARITY.md) and [suggestion tracker](SUGGESTIONS.md#implementation-status). The design chapters below distinguish working features from proposals.

## Read the plan

| Document | Question it answers |
| --- | --- |
| [Installation](docs/install.md) | How do I install, update or uninstall KScript? |
| [First application](docs/guide.md) | How do I write, test and ship a program with multiple files? |
| [Projects and generators](docs/scaffolding.md) | How do I set a main function, scaffold an API or generate a component? |
| [Documentation site](site/README.md) | How do I build and publish the documentation? |
| [Language and calls](docs/language.md) | What stays familiar and which changes break existing scripts? |
| [Native types](docs/native-types.md) | How do values, operators, editor hints and extensions agree? |
| [Elegant library blocks](docs/elegant-blocks.md) | How can routes, environments, models and queries read as declaratively as the C# version? |
| [Quickstart](docs/quickstart.md) | What is the syntax and call grammar in one screen, for people and coding agents? |
| [Docs parity](docs/docs-parity.md) | Which C# documentation features does `kscript docs` cover, and which are open? |
| [Language contradictions](docs/contradictions.md) | Where does the language disagree with itself or its documentation, and what is proposed? |
| [Compiler and platforms](docs/compiler.md) | How will scripts and native executables share semantics? |
| [Packages](docs/packages.md) | How does an author publish one small, explicit API? |
| [Security](docs/security.md) | What may each dependency do and how do we prove the limits hold? |
| [LLM and developer tooling](docs/llm.md) | How can a model learn the installed language, inspect internals and verify its work offline? |
| [Quickstart](docs/quickstart.md) | What is the shortest path from install to a running app? |
| [Docs command parity](docs/docs-parity.md) | Which documentation features exist offline, on the site and as gaps? |
| [CI/CD](docs/ci-cd.md) | What catches a defect locally, on a PR, at merge and before release? |
| [Cut a release](docs/ci-cd.md#cut-a-release) | How do I preview a version bump and publish the verified binaries? |
| [Performance](docs/performance.md) | How do we measure speed, memory and executable size against Go and PHP? |
| [Application benchmarks](docs/application-benchmarks.md) | How do HTTP, HTML and JSON requests compare with Go and PHP? |
| [16 December measurements](docs/performance-2026-12-16.md) | How does the current compiler compare to the published CLI, Go and PHP under load? |
| [0.1.5 performance](docs/performance-0.1.5.md) | How fast are first builds and structural edits, and what does the bundled runtime cost? |
| [0.1.4 performance](docs/performance-0.1.4.md) | Which Linux workloads led Go on execution and memory, and when does Go build faster? |
| [Linux performance report](docs/performance-2026-12-15.md) | Where did 0.1.3 lead Go and PHP and which gaps remain? |
| [Example length audit](docs/conciseness.md) | How much application code does each example require compared with the original KScript? |
| [Delivery and migration](docs/roadmap.md) | What gets built first and when can an existing project switch? |
| [Site migration checks](docs/migration-acceptance.md) | Which checks must pass before Outcoded and the documentation site can move? |

## Decision record

| Status | Direction |
| --- | --- |
| Preserve | Native types and refinements, meaningful literals, property access with `.`, operations with `->`, optional arguments, named alternatives and bare flags. |
| Design baseline | Use camelCase for new APIs. Remove mandatory variable and function sigils while retaining handle literals. Require migration tooling and ambiguity tests before freezing the grammar. |
| Required from the first change | Fast checks, reproducible builds, secure package boundaries and a regression test for every confirmed defect. |
| Prototype first | Rust frontend, typed intermediate representation, bytecode VM and LLVM backend. Measure compilation, startup and runtime performance independently. |
| Package boundary | Keep framework and developer tooling optional. Ship production builds without the formatter executable or MCP implementation. A project can narrow tool availability through labels. |
| Runtime prototype | [Reference counting](docs/compiler.md#automatic-memory-reclamation) for immutable lists and maps, lexical cleanup and optional GC telemetry on both execution paths. |
| Open | Cycle collection for mutable graphs, unquoted paths, error propagation, platform minimums, extension isolation technology. |

Start with [milestone 0](docs/roadmap.md). For each decision that changes observable behaviour, record the old behaviour, new rule, example, migration and test in the relevant chapter.
