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

To pin a release and its library catalogue, see [pin a release](docs/install.md#pin-a-release-and-library-catalogue).

### Update

Run `kscript update` to update your managed CLI in place. It detects your installed profile. See [update details](docs/install.md#update-kscript).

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

The [project generators](docs/scaffolding.md) are `kscript make app` and `kscript make lib`. A project's entry is `main.kscript`.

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

[Source libraries](https://github.com/orimovo/kscript-libraries) supply HTTP, file access, HTML components, tests and other APIs. The application declares what it imports. The person running it grants access to specific paths, addresses or executables.

```sh
kscript make app site --web
cd site
kscript check web.kscript --locked
kscript run web.kscript --serve --read data --listen 127.0.0.1:8080 --locked
```

The development build on main also accepts `kscript serve --read data --port 8080 --locked`. A new `--api` or `--fullstack` project runs with `kscript serve --service local` and [saves what it gets](docs/scaffolding.md#a-site-that-saves). Both start a plain HTTP listener on the local machine. The default port is 8000. See [local and public HTTP](docs/security.md#serving-http).

Visit [localhost on port 8080](http://127.0.0.1:8080). The [web starter](docs/packages.md#web-starter) explains the routes and permissions. The [package guide](docs/packages.md#choose-libraries-by-label) covers dependency labels and omitting developer tools from deployment.

With the development CLI and matching catalogue, [choose a named environment](docs/packages.md#named-run-environments) with `kscript run --env test`. Preview it first with `kscript run --env test --plan`. Also try [text routes](docs/packages.md#text-routes) or [registered deployment targets](docs/packages.md#environment-and-deployment-commands). Both use [typed library blocks](docs/blocks.md#typed-blocks-from-libraries). The CLI can list targets and preview a plan offline.

Libraries define blocks that read declaratively. `bootstrap {}` lists a project's route and policy files, handlers declare only what they use (no `ctx`), and `interface` composes with `with [A, B]`. See [typed blocks](docs/language.md#library-block-features), [grouped routes](docs/packages.md#grouped-routes) and the runnable [schema example](examples/blocks/main.kscript) (`kscript examples/blocks/main.kscript`).

## Editor support

Open a `.kscript` file in a trusted VS Code workspace. Use **F12** for a definition, **F2** to rename a symbol, **Ctrl+F5** to run and **F5** to debug. The [extension](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-ide) includes an offline reference, signature help and a Testing view for `*.test.kscript` files.

Run **KScript: Select Project for Navigation** to include closed files in one trusted folder. Use **Shift+F12** to inspect references before renaming. Choose **Open files only** to end [project indexing](docs/llm.md#connect-an-ide).

For [FlowIDE desktop](docs/install.md#flowide-desktop), import the KScript VSIX from the library release. Type `f` inside a function to try the loop snippets. Use **KScript: Add Import** to choose a module or library.

Use `kscript ide install` to reinstall a registered extension. Other editors can start [the language server](docs/llm.md#connect-an-ide) with `kscript lsp --env dev`. The server analyses open buffers. Use **Check File** for a full project check.

## Contributing

Read the [contribution guide](CONTRIBUTING.md). Progress is in `progress/`, one file per change (earlier history in [PROGRESS.md](PROGRESS.md)), open findings in [SCRATCHPAD.md](SCRATCHPAD.md) and performance experiments in [SUGGESTIONS.md](SUGGESTIONS.md#implementation-status).

## Read the plan

Start with the [implementation sequence](plans/plan-index.md) for the proposed changes before 1.0. Examples in these plans describe future syntax. Use the language guide below for the installed dialect.

- [Language](plans/plan-language.md), [application structure](plans/plan-application.md) and [views and actions](plans/plan-web.md)
- [Runtime and platforms](plans/plan-runtime.md) and [tools for developers and agents](plans/plan-agent-tooling.md)
- [Integration tests](plans/plan-integration.md) and [release and migration](plans/plan-release.md)

| Document | Question it answers |
| --- | --- |
| [Installation](docs/install.md) | How do I install, update or uninstall KScript? |
| [First application](docs/guide.md) | How do I write, test and ship a program with multiple files? |
| [Projects and generators](docs/scaffolding.md) | How do I set a main function, scaffold an API or generate a component? |
| [Documentation site](site/README.md) | How do I build and publish the documentation? |
| [Language and calls](docs/language.md) | What is the call grammar? |
| [Library blocks](docs/blocks.md) | How do typed library blocks work? |
| [Native types](docs/native-types.md) | How do values, operators, editor hints and extensions agree? |
| [Web pages](docs/web.md) | How do I use web pages? |
| [Routes and APIs](docs/http.md) | How do I use routes and APIs? |
| [Components](docs/components.md) | How do I use components? |
| [Settings and environments](docs/settings.md) | How do I give an application its settings, secrets and environments? |
| [Sign-in](docs/auth.md) | How do I use sign-in? |
| [Desktop dialogs](docs/desktop.md) | How do I use desktop dialogs? |
| [Documents](docs/documents.md) | How do I use documents? |
| [Stylesheets](docs/stylesheets.md) | How do I use stylesheets? |
| [Databases](docs/database.md) | How do I use databases? |
| [Caching](docs/cache.md) | How do I use caching? |
| [Redis](docs/redis.md) | How do I use Redis? |
| [Search](docs/full-text-search.md) | How do I use search? |
| [Storage](docs/storage.md) | How do I use storage? |
| [Queues and jobs](docs/queues.md) | How do I use queues and jobs? |
| [Scheduling](docs/scheduling.md) | How do I use scheduling? |
| [Mail](docs/mail.md) | How do I use mail? |
| [AI chat](docs/ai.md) | How do I use AI chat? |
| [MCP server](docs/mcp.md) | How do I use MCP server? |
| [Types and validation](docs/types.md) | How do I use types and validation? |
| [Errors](docs/errors.md) | How do I use errors? |
| [Lists, maps and grids](docs/collections.md) | How do I use lists, maps and grids? |
| [Graphs](docs/graphs.md) | How do I use graphs? |
| [Shapes and masks](docs/shapes.md) | How do I use shapes and masks? |
| [Converting formats](docs/convert.md) | How do I use converting formats? |
| [Testing](docs/testing.md) | How do I use testing? |
| [The shell](docs/shell.md) | How do I try a few lines? |
| [Debugging](docs/debugging.md) | How do I use debugging? |
| [Editor](docs/editor.md) | How do I use editor? |
| [Format and lint](docs/formatting.md) | How do I use format and lint? |
| [Quickstart](docs/quickstart.md) | What is the syntax and call grammar in one screen, for people and coding agents? |
| [Moving from C#](docs/moving-from-csharp.md) | Which forms of the C# KScript mean something else here, and what do I write instead? |
| [Docs parity](docs/docs-parity.md) | Which C# documentation features does `kscript docs` cover, and which are open? |
| [Development status](docs/status.md) | Which checks run, how does parity with the C# version stand and what gates a site migration? |
| [Compiler and platforms](docs/compiler.md) | How do scripts and native executables share semantics? |
| [Packages](docs/packages.md) | How does an author publish one small, explicit API? |
| [Security](docs/security.md) | What may each dependency do and how do we prove the limits hold? |
| [Processes and services](docs/processes.md) | What runs as its own process or serves a connection, and within what limits? |
| [LLM and developer tooling](docs/llm.md) | How can a model learn the installed language, inspect internals and verify its work offline? |
| [CI/CD](docs/ci-cd.md) | What catches a defect locally, on a PR, at merge and before release? |
| [Claude cloud sessions](tools/cloud-setup.md) | How do I set up a Claude cloud machine to work on KScript? |
| [Cut a release](docs/ci-cd.md#cut-a-release) | How do I preview a version bump and publish the verified binaries? |
| [Performance](docs/performance.md) | How do we measure speed, memory and executable size against Go and PHP? |
| [Delivery and migration](docs/roadmap.md) | What gets built first, and what questions are open? |

## Design principles

| Principle | Rule |
| --- | --- |
| Types | Native types, refinements and meaningful literals. `.` reads properties, `->` calls methods. camelCase, optional arguments, named alternatives, bare flags |
| Small core | The compiler and runtime stay small. Frameworks and developer tools are separately selectable libraries and executables. Production builds omit the formatter and MCP |
| Security | Packages declare what they import and the person running a program grants access. Every confirmed defect gets a regression test |
| Backends | A Rust frontend, typed IR, bytecode VM and standalone native builds share one semantic model. [Memory](docs/compiler.md#automatic-memory-reclamation) is reference counted |
| Open | Cycle collection for mutable graphs, unquoted paths, error propagation, extension isolation. See the [open questions](docs/roadmap.md#open-language-questions) |
