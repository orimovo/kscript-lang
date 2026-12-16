# Packages and extensibility

[Plan](../README.md) · [Security](security.md) · [Native types](native-types.md)

## Web starter

The [libraries repository](https://github.com/orimovo/kscript-libraries) owns the KScript packages. The [installer](install.md) fetches the latest stable library catalogue. The developer CLI reads it on demand to create a working project offline. Applications use their own dependencies and graph locks.

```sh
kscript new --web site
cd site
kscript check web.kscript --locked
kscript run web.kscript --serve --read data --listen 127.0.0.1:8080 --locked
```

On main use `kscript serve --port 8080 --read data --locked` for the same server. In a generated API or full-stack project, `kscript serve` works without a file grant. The command finds the project entry, binds only to loopback and prints the actual HTTP URL. For a free port use `--port 0`. See [serving HTTP](security.md#serving-http).

Try `curl http://127.0.0.1:8080/`, `curl -I http://127.0.0.1:8080/health` and `curl -d hello http://127.0.0.1:8080/echo`. With `--serve` the listener stays open between requests. Omit that option to handle a single request. On current main, add `--workers 4` after `--serve` for up to four concurrent handlers. Put `--locked` last. The range is 1 to 32 and the default is one. The [worker tests](../tests/service_workers.rs) keep a client waiting while a second worker handles a failed request and serves the next one. See the [grant and resource limits](security.md#grants-for-library-adapters).

The [entry point](https://github.com/orimovo/kscript-libraries/blob/main/libraries/web.kscript) imports the file and HTTP adapters, calls [the home component](https://github.com/orimovo/kscript-libraries/blob/main/libraries/_components/home.kscript) and replies with HTML. Components are ordinary checked functions. In the [card](https://github.com/orimovo/kscript-libraries/blob/main/libraries/_components/hello-card.kscript), the fenced literal passes text unchanged to the [renderer](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-html/src/index.kscript). Text slots are escaped once. No JavaScript, YAML, XML script interpreter or automatic folder discovery is involved.

````kscript
import "kscript/html" as html

export fn render(name: string): string {
    let card = ```html
<article class="hello-card">
  <h1>Hello, {name}!</h1>
</article>
```
    return html.render(card, {name: name})
}
````

An input of `Jo & <friends>` renders as `Jo &amp; &lt;friends&gt;`. Use trusted templates. The renderer restricts substitutions to text positions. Attribute slots, script tags and style tags are unsupported. Keep application logic and loops in KScript. Dynamic event handlers, live state and automatic component tags remain future work.

## Build a local library today

With the compiled `kscript` on your PATH, start in an empty directory. Run `kscript new --lib acme/math math`. The generated `math/kscript.json` declares a library whose entry point is `math/src/index.kscript`.

```kscript
export fn double(value: int): int => value * 2
```

In the application directory beside `math/`, save this as `kscript.json`.

```json
{"schemaVersion":1,"dependencies":{"acme/math":{"path":"math"}}}
```

Save this as `main.kscript`.

```kscript
import "acme/math" as math
echo math.double(21)
```

```sh
kscript lock main.kscript
kscript tree main.kscript --locked
kscript tree main.kscript --why acme/math
kscript run main.kscript --locked
```

The output field is `42`. Review and commit the lockfile. Editing the library requires a deliberate lock refresh. Keep helpers private by omitting `export`. The compiler loads each reachable module once and binds calls to numeric function IDs before execution. A loop can call an imported function without resolving the package on every iteration. The [performance gate](performance.md) compares imported and local calls.

Only local source packages and relative source imports work today. See the [shop](../examples/shop/main.kscript) for money, named parameters and flags. Read the [lockfile trust boundary](security.md) before using external code.

The `--why` query requires an intact lock even if you omit `--locked`. It walks the verified graph and returns one shortest chain, breaking ties by alias. Results include relative paths, version, local origin, source and manifest SHA-256 digests and effective grants. [Tests](../tests/packages.rs) cover shared dependencies and edits outside the reported chain.

### Give an independently authored library a host operation

The host-enabled developer build can check a new adapter without a compiler release. For example, create a package with `kscript new --lib acme/config config`. In `config/src/index.kscript`, export just the operation your application needs.

```kscript
export fn greeting(): string => hostRead("welcome.txt")
```

Give the application this `kscript.json`. A library cannot add permissions to its own manifest.

```json
{"schemaVersion":1,"dependencies":{"acme/config":{"path":"config","host":["read"]}}}
```

Import it in `main.kscript`.

```kscript
import "acme/config" as config
echo config.greeting()
```

Place a UTF-8 `welcome.txt` inside a private directory named `messages`. Review the dependency source before generating the lock.

```sh
kscript lock main.kscript
kscript tree main.kscript --why acme/config
kscript run main.kscript --read messages --locked
```

Removing the runtime grant produces `KS_GRANT`. Editing the library invalidates the lock. The adapter could read **any permitted file** under the granted root, so keep unrelated files elsewhere. See [operation scope](security.md#third-party-host-operations) and [the regression suite](../tests/package_authority.rs).

## Choose libraries by label

### Inspect installed libraries

Run `kscript lib list` (or `kscript lib ls`) at the project root. It reads direct declarations and the current selection. A package excluded by a label is shown as omitted. `kscript lib list --global` shows user-wide declarations and installed command snapshots, including the IDE. The inventory excludes catalogue entries that have never been added. Use `kscript tree main.kscript` to follow imports.

Neither list command creates a directory, modifies a lock or executes a command. Append `--json` to read `result.libraries` in a script. The [inventory test](../tests/commands.rs) checks that listing cannot restore omitted tools or expose stored command source.

### Select labels

Start with `kscript new --app demo` and enter the new directory. The [starter manifest](../examples/starter/kscript.json) includes two tools. Add local libraries under the same `dependencies` key. For example, an application with a pricing library and an optional batch processor could use the following manifest.

```json
{
  "schemaVersion": 1,
  "dependencies": {
    "acme/pricing": { "path": "libs/pricing" },
    "acme/jobs": { "path": "libs/jobs", "labels": ["batch", "internal"] },
    "kscript/mcp": { "version": "0.1.0", "labels": ["dev", "local"] },
    "kscript/fmt": { "version": "0.1.0", "labels": ["dev", "ci"] }
  }
}
```

Labels are **exclusion tags**. A match on **any** tag excludes that dependency. Custom labels can describe deployment roles without changing the compiler. Use lowercase letters, digits and interior hyphens. An unlabelled library is always eligible. `devDependencies` is shorthand for development dependencies with `dev` and `local` labels.

| Destination | Select local inputs | Result for this example |
| --- | --- | --- |
| Developer | `kscript lib get` | Select every declared dependency |
| CI | `kscript lib get --omit=local` | Keep the formatter and both libraries, omit MCP |
| Web production | `kscript lib get --omit=dev,local,ci --omit=batch` | Keep pricing only |
| Worker production | `kscript lib get --omit=dev,local,ci` | Keep pricing and jobs |

`lib get` operates offline. It checks selected local inputs and records the omission set in `kscript.libs.lock` beside the manifest. Each successful call replaces the previous selection. Run it without omissions to restore eligibility. It neither downloads binaries nor deletes source folders. Use separate build directories for different deployment profiles. Re-run selection after editing the manifest. Importing an excluded package fails, including when the code is still present on disk. Separate entry points make required imports explicit.

Three decisions stay independent.

1. **Selection** filters dependencies and tools. Review the selected and omitted names in the command result.
2. **Execution environment** defaults to `prod`. Use `--env dev`, `--env local`, `--env ci` or `KSCRIPT_ENV`. An explicit production setting blocks promotion. `build` and `emit-rust` require an explicit non-production flag to include developer code, even from a development shell. The labels `dev`, `local` and `ci` also mark source packages as development-only. Custom labels alone do not grant permissions.
3. **Integrity** comes from reviewed graph locks. `kscript lock main.kscript` writes `kscript.lock`. `kscript lock main.kscript --env dev` writes `kscript.dev.lock` for non-production use. The files cannot substitute for each other. Both cover the root manifest, so refresh and review both after changing declarations. Use `--locked` when building or running.

```mermaid
flowchart TD
    A["kscript.json and requested omissions"] --> B{"Any label matches?"}
    B -- Yes --> C["Exclude from resolution"]
    B -- No --> D{"Allowed in this environment?"}
    D -- No --> C
    D -- Yes --> E{"Source or tool?"}
    E -- Source --> F["Verify graph lock and compile reachable imports"]
    E -- Tool --> G["Require installed tool support"]
    F --> H["Application executable"]
    G --> I["Developer or CI command"]
```

### Install and select tools

Use the [prebuilt installer](install.md) to install `kscript`. The developer profile includes the formatter, the two protocol packages and host support. The production CLI excludes these features.

An absolute `KSCRIPT_HOME` overrides the user configuration directory. The CLI uses the current directory's manifest for tool declarations. If there is no local manifest, the installed CLI checks its installation root, normally `~/.kscript/kscript.json`. To enable user-wide tools, put the [starter declarations](../examples/starter/kscript.json) there and run `kscript lib get --global`. A local project takes precedence even when its pin is invalid or omitted. Application imports never search user-wide tools. Keep the installation directory trusted.

| Command | Where it runs |
| --- | --- |
| `kscript mcp --env local` | The development CLI needs the optional MCP library and its exact project or user declaration. The read-only service is available in local and dev. |
| `kscript fmt main.kscript --env ci` | The CLI invokes its installed sibling `kscript-fmt`. Formatting is available in dev, local and CI. The compiler never searches a package for an executable. |
| `kscript context` | Show the selected environment, registered commands and installed build features. A registered command may be unavailable. |

The formatter executable may also be invoked directly by CI. Omissions govern KScript's resolver and dispatcher. A person who can execute arbitrary installed programs can run a helper directly. Exclude those binaries from production images. A future signed tool installer should support side-by-side project and user versions, explicit updates, uninstall, digest verification and revocation. Never run install hooks or load arbitrary project-native plugins inside the compiler.

## What changes

The existing system has several useful concepts. [Runtime packages](https://github.com/orimovo/kscript/blob/master/KScript.IO/IOPackage.cs) register commands and implementations in C#. [Source libraries](https://github.com/orimovo/kscript/blob/master/docs/projects.md) use library discovery and `lib add`. [Providers](https://github.com/orimovo/kscript/blob/master/docs/environments.md) have a separate installation lifecycle. [Extensions](https://github.com/orimovo/kscript/blob/master/docs/extending.md) can add methods to types.

The proposal gives authors one manifest, one resolver, scoped graph locks and one public entry point per package. Preserve different execution privileges. Keep the core small enough that installing a string helper does not pull in a web server or deployment tools.

| Kind | What it exposes | Where it runs |
| --- | --- | --- |
| Standard module | Explicit `std/io` or `std/http` import | Optional library over bounded host operations. HTTP routing stays outside the core. |
| Library | Functions, types, scoped methods, middleware, components | Checked KScript with declared effects |
| Provider | Typed deployment or development operations | Separately authorised isolated process, excluded from app builds |
| Foreign extension | Versioned interface and explicit data exchange | Isolated worker or restricted WebAssembly prototype. No third-party in-process native loading by default |

## A small package

```text
acme/reports/
  kscript.json
  src/index.kscript
  src/internal/render.kscript
  tests/render.kscript
  examples/basic.kscript
  README.md
  LICENSE
```

Proposed manifest for a library that produces a report string. The application writes the file.

```json
{
  "schemaVersion": 1,
  "name": "acme/reports",
  "kind": "library",
  "version": "1.0.0",
  "exports": { ".": "src/index.kscript" },
  "dependencies": {},
  "capabilities": []
}
```

Only declared exports are importable. Forbid deep imports and implicit global registration. Derive signatures, documentation, permission requirements and editor hints from exported declarations. Split registration metadata from host implementation. Validate descriptors without running author code. Make extension methods opt-in at the import site. Diagnose collisions with both origins and require qualification. Disallow dependency overrides of core validation, secret handling or operators.

## Author and consumer workflow

Proposed commands share a resolver and policy engine.

| Command | Contract |
| --- | --- |
| `kscript new --lib acme/reports` | Scaffold the layout, smoke test and minimal manifest |
| `kscript add acme/reports@1` | Resolve against the configured registry, preview dependency and permission changes and update the manifest and lock deliberately |
| `kscript restore --locked --offline` | Use verified cached artifacts, fail on missing input or drift, never run hooks |
| `kscript tree --why acme/reports` | Explain dependency edges, selected version, origin, digest and effective grants |
| `kscript audit` | Report advisories and affected symbols, unknown coverage and remediation |
| `kscript update acme/reports` | Show API, provenance and permission differences before acceptance |
| `kscript pack --dry-run` | Show allowlisted files, licence, export diff, size and deterministic digest |
| `kscript publish` | Require separate publisher authority, verified provenance and immutable versions |

### Resolution rules

Bind each namespace to an explicit registry and publisher identity. Never fall back from private names to public sources. Reserve `std`. Reject ambiguous names, cycles, incompatible constraints and unsupported toolchains with a dependency chain. Start with one resolved version per identity. Pin Git sources to full revisions and content digests. Restrict local overrides to explicit development configuration.

The application commits `kscript.lock` with every transitive identity, exact version, source, digest, dependency edge, variant, declared effects and verification metadata. Keep grants in application policy, separate from dependency requests. Verify cached bytes on use. A new digest under an existing release, changed signing identity or permission expansion blocks unattended updates.

## Migration exercise

Port `integer-math` as a pure library, `app-cache` with a narrow cache interface, `request-id` as explicit middleware and a deployment provider in isolation. Map old imports and existing pinned versions to qualified identities. Emit a reviewable manifest and lock diff. Keep legacy install commands as transitional frontends where equivalent. Refuse ambiguous or unverified mappings. Compare behaviour, public API, documentation, cold restore time and shipped binary contents before retiring any old path.

## Library commands and imported methods

Developer installs include a separate offline catalogue. Run `kscript lib add kscript/test` or `kscript lib add kscript/http@^0.2.0` in your project. Application dependencies are local paths. The command preserves existing user files and reports the manifest and source digests. Run `kscript lock main.kscript` after reviewing new imports and require `--locked` for deployment. The included version must match your selector.

A self-contained library can register a command by adding `"commands": {"greet": "run"}` to its library manifest. Its exported entry point can be as simple as

```kscript
export fn run(args: list): map => {message: args->join(" ")}
```

Run `kscript lib add ./my-library` explicitly, then `kscript greet hello world`. The CLI saves a snapshot in the installation's tools directory. It admits a single command per installed package, no imports, no executable hooks and no implicit grants. Ordinary command results are data. Only the reviewed `kscript/ide` entry can request VS Code installation. A package cannot shadow a core command. Explicit production mode disables developer tools.

A direct import can offer a method using a required, typed first parameter named `self`. With `export fn doubled(self: int): int => self * 2` in `math.kscript`, the following compiles to a normal call.

```kscript
import "./math.kscript" as math
echo 21->doubled()
```

A name collision requires a qualified call such as `math.doubled(21)`. There is no global method registry. The CLI resolves imported completion candidates against the project graph. The isolated language server handles a single buffer at a time.

## Environment and deployment commands

Run these commands from the project root using the developer CLI. The [example](../examples/deploy/environments.kscript) defines two deployment targets. Save it as `environments.kscript`.

```sh
kscript lib add kscript/providers
kscript lib add kscript/docker
kscript lock environments.kscript --env dev
kscript deploy --env staging --plan
```

```kscript
import "kscript/providers" as providers
import "kscript/docker" as docker

export fn environment(name: string): docker.Environment {
    assert(name in ["staging", "production"])
    let image = "registry.example.org/team/worker@sha256:" + "a"->repeat(64)
    let base = providers.setup("production")->run("site", "web.kscript", port: 8080, restart: "unless-stopped")
    let selected = name == "staging" ? providers.setup("staging", parent: base)->run(port: 8081) : base
    return docker.target(selected, image)
}
```

The project exports a function returning a typed environment. A [library manifest](https://github.com/orimovo/kscript-libraries/blob/main/libraries/kscript-docker/kscript.json) names the command, selector option, input file, project export and handler. The compiler binds both calls in one graph. For this library the result is equivalent to `docker.deploy(name, environment(name))`. The selector is a string value, never generated source code. The host rejects top-level statements, output and host effects in the planning graph. A different library can register another command using the same contract. See [the custom command test](../tests/commands.rs).

The default operation returns a JSON plan. `--env production` identifies the target. It does not switch the caller's dependency profile. Running the command under `KSCRIPT_ENV=prod` is denied. Omission of the development dependencies also disables it. Use a development or CI environment to build and approve the plan.

Review the project entry, dependencies, plan and image digests. Supply an installed Docker Compose CLI with an absolute path to apply the plan, for example `kscript deploy --env staging --exec /usr/bin/docker`. This requires a matching development graph lock. The lock covers imported dependencies. Review the editable application entry separately. Install the images by digest on the target beforehand. The Docker library requests Compose `up --detach --no-build --wait` with the plan on standard input. Each required variable also needs `--pass-env NAME`. See the [Docker requirements](https://github.com/orimovo/kscript-libraries/tree/main/libraries/kscript-docker) and [permission boundary](security.md#command-and-process-grants).

| Original provider capability | Current implementation |
| --- | --- |
| Named environments and inheritance | Typed function and immutable setup snapshots, explicit target selection |
| Runtime settings | Script, service and site plans, health check settings, restarts, required variable names and nested configuration |
| Compose dependencies | Add, replace or remove named services with digest-pinned images |
| Local deployment | Docker Compose plans and explicitly granted execution. Health probes need an image with a suitable listener and curl |
| Environment discovery, defaults, reload and hooks | Pending. No automatic package code execution |
| Remote server, registry, upload, rollback and backups | Pending separate provider packages and recovery tests |
| Original provider catalogue | Pending migration. The Redis client performs operations on a running server. Provisioning one is a separate responsibility |

## Select a package version

`kscript lib add kscript/graph@latest` selects the stable version from your installed catalogue. Update the catalogue by running the installer again. The offline catalogue contains one version of each included library. `stable` is an alias for `latest`. Use `alpha`, `beta`, `rc` or `preview` to opt into the corresponding prereleases. A missing version fails. Exact versions, caret and tilde ranges, wildcard components, comparisons and alternatives such as `'>=0.2.0 <0.3.0 || ^1.0.0'` are supported. A range only admits a prerelease when its matching branch names a prerelease of that same major, minor and patch. Metadata has no precedence. Exact package pins include metadata.

The CLI records the selected version, manifest digest and entry source digest in the application and `kscript.libs.lock`. A modified pinned file fails selection and loading. Existing local files and user declarations are preserved. Use `kscript lib add kscript/mcp`, `kscript/lsp`, `kscript/fmt` or `kscript/debug` for declarations that select tools supplied with the distribution. Adding a library never runs a build script. A [package-specific CI build](https://github.com/orimovo/kscript-libraries#custom-ci-builds) prepares extra artifacts on the publisher's builder.

The libraries repository creates immutable tags such as `http/v0.2.0` once the checks on main pass. A separate `kscript/vX.Y.Z` tag identifies the collection used by a compiler release. No moving tag is needed for channel selection.

## Exporting library contracts from separate files

A library can keep its types, enums, constants and interfaces in named files. Declare them in the package manifest. Only the entry contains executable definitions.

```json
{
  "schemaVersion": 1,
  "kind": "library",
  "name": "acme/orders",
  "version": "1.0.0",
  "exports": { ".": "src/index.kscript" },
  "parts": ["src/types.kscript", "src/status.kscript"],
  "dependencies": {}
}
```

For example, put `export enum Status { open, paid }` and `export const defaultStatus: Status = Status.open` in `src/status.kscript`. Clients can write `let state: orders.Status = orders.defaultStatus`. The compiler resolves a default argument in the defining module. The editor offers constants in value positions and navigates to the declaring file.

Each part has its own parser and shares the package namespace. Consumers import one package and use its public names, such as `orders.Status.paid`. Mark each public declaration with `export`. Keep internal declarations private. The manifest lists direct children of `src` in order. Duplicate paths, traversal, extra entry points and statements in a declaration file fail during checking. The catalogue, installed source pin and application lock cover every listed part. Older packages with just one source file keep their original hashes.

A library can declare `"kscript/sql": {"shared": true}` under `dependencies`. The application chooses that dependency once, by path and pin, and determines its environment labels. Install shared dependencies first. A missing or omitted shared library causes resolution to fail. Libraries cannot choose a path outside their package using this feature.

See the [notebook](https://github.com/orimovo/kscript-libraries/tree/main/examples/notebook) for the typed web, SQL, ORM and authentication APIs. Read the [service grant](security.md#optional-service-processes) before allowing libraries to call native services.
