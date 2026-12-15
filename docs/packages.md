# Packages and extensibility

[Plan](../README.md) · [Security](security.md) · [Native types](native-types.md)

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
kscript run main.kscript --locked
```

The output field is `42`. Review and commit the lockfile. Editing the library requires a deliberate lock refresh. Keep helpers private by omitting `export`. The compiler loads each reachable module once and binds calls to numeric function IDs before execution. A loop can call an imported function without resolving the package on every iteration. The [performance gate](performance.md) compares imported and local calls.

Only local source packages and relative source imports work today. See the [shop](../examples/shop/main.kscript) for money, named parameters and flags. Read the [lockfile trust boundary](security.md) before using external code.

## What changes

The existing system has several useful concepts. [Runtime packages](https://github.com/orimovo/kscript/blob/master/KScript.IO/IOPackage.cs) register commands and implementations in C#. [Source libraries](https://github.com/orimovo/kscript/blob/master/docs/projects.md) use library discovery and `lib add`. [Providers](https://github.com/orimovo/kscript/blob/master/docs/environments.md) have a separate installation lifecycle. [Extensions](https://github.com/orimovo/kscript/blob/master/docs/extending.md) can add methods to types.

The proposal gives authors one manifest, one resolver, one lockfile and one public entry point per package. Preserve different execution privileges. Keep the core small enough that installing a string helper does not pull in a web server or deployment tools.

| Kind | What it exposes | Where it runs |
| --- | --- | --- |
| Standard module | Explicit `std/io`, `std/http` or similar API | Toolchain implementation behind checked host interfaces |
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
