# Security by default

[Plan](../README.md) · [Packages](packages.md) · [CI/CD](ci-cd.md)

Aim to prevent specific failures in ordinary projects. A stronger default is a testable property of a particular workflow. No language or pipeline can guarantee zero defects.

## Comparisons worth proving

| Reference behaviour | Proposed KScript guarantee | Release evidence |
| --- | --- | --- |
| [Go module authentication](https://go.dev/ref/mod#authenticating) uses checksums and a checksum database for applicable modules. | Verify content, bind the publisher and origin, and require review of added authority even for an authentic update. | A correctly signed update requesting network access is blocked pending policy review. |
| [Deno's security model](https://docs.deno.com/runtime/fundamentals/security/) describes shared privileges for modules on the same thread. | A library receives only explicitly delegated capabilities, even when the application has wider access. | A report formatter cannot use its host application's database connection or outbound network by default. |
| [Cargo build scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html) can run package code during builds. | Dependency restore, analysis and ordinary builds execute no package-provided scripts, macros or plugins. | A fixture containing a build hook is rejected without side effects. |
| PHP/Laravel and Go web services are comparison workloads. | Generated routes have explicit access policies, typed input, escaped output and parameterised values by default. | Run matched applications against the same black-box validation and authorisation tests. |

Compare pinned versions and document default versus hardened configurations, dependencies and platform differences. Publish only reproduced results. These are design goals, with no comparative security claim yet.

## Threat model and authority

Protect source, credentials, user data, filesystem, build runners, signing keys and published artifacts. Assume malformed input, an untrusted project opened in an editor, a compromised dependency, a hostile archive or a faulty extension. Trusted components include the verified compiler, host broker, OS isolation and approved signing roots. Document residual risk from compromise of those components, side channels and deliberate disclosure through legitimately granted resources.

1. Packages request effects. The application grants narrowly scoped rights. Deployment policy can reduce them further. The effective set is the intersection of request, application grant, caller delegation and environment limits. A missing grant denies access.
2. Pass opaque, scoped handles through checked host interfaces for files, network destinations, secrets, environment keys, subprocesses, database operations and device access. No ambient raw filesystem, process or socket entry points. Do not inherit grants through transitive dependencies, callbacks or tasks. Check every host operation, including deferred ones.
3. Check statically known effects during compilation. Enforce dynamic scopes at runtime in both backends. Preserve checks through optimisation. Bind access to opened resources, account for links and platform path rules, validate network destinations on redirects and bound time, bytes and concurrency.
4. Run untrusted executable extensions in isolated workers with minimal credentials, bounded messages, CPU and memory limits, timeouts and cancellation. Refuse unsupported isolation modes. Native machine code in the same address space is outside this isolation guarantee.
5. Produce a redacted explanation of the requesting package, operation, denied scope and policy source. No automatic permission escalation. Keep development, test, production and deployment policies separate.

**Example.** A backup application gets read access to a selected input and write access to a chosen destination. Its formatter receives a data stream. Its storage adapter receives only the destination handle. Its deployment provider receives no application runtime access. Tests must show the intended copy succeeds and unrelated file, environment and network operations are denied.

## Language and framework defaults

- Bounds and overflow checks in release builds, definite assignment, explicit nullable access, checked conversions, exhaustive matching and explicit handling of fallible results. Isolate and review unsafe runtime code and foreign interfaces.
- Enforce task lifetimes, safe sharing and cancellation. Test cleanup after errors and bounded recursion, parsing, decompression, regex evaluation and request sizes.
- Use secret values with redacted output, explicit disclosure and dedicated password hashing APIs. Keep secrets out of generated binaries, fixtures, agent context, crash reports and telemetry.
- Bind SQL values separately from query text. Allowlist identifiers. Escape HTML by output context. Require explicit reviewable APIs for raw output. Validate request shape and resource ownership independently. Deny unclassified routes until declared public or protected.
- Provide secure session defaults, CSRF controls for cookie-authenticated writes, rate limits, restricted cross-origin defaults, request deadlines and generic production errors. Test with two distinct users and synthetic data.

## Supply chain and response

Verify signatures against configured trust roots, key rotation and revocation state before unpacking. Reject archive entries outside the package root, unsafe links, duplicate names after normalisation and excessive expansion. Separate untrusted caches from release inputs. Record the compiler, dependencies, provenance, checksums and software bill of materials for each artifact.

Publish a private reporting channel and supported-version policy before public preview. Assign a security owner to triage, reproduce with a minimal private fixture, patch supported branches, rotate affected credentials, withdraw compromised versions and publish verified replacements and an advisory. Rehearse revocation and rollback before stable release.
