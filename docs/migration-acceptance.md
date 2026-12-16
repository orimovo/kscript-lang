# Can Outcoded and the KScript site switch runtimes?

**Keep both sites on their current runtime.** The 16 December 2026 Linux x64 preflight passed two small, synthetic application tests. Both original source trees still have migration blockers. Neither site ran, and no service, database, DNS record or deployment changed.

## What the preflight found

| Local snapshot label | Scripts accepted unchanged | Views with legacy markers | Service hints by file |
| --- | ---: | ---: | --- |
| Outcoded `613cb71` | 0 of 58 | 10 of 10 | 10 database, 4 identity, 2 outbound HTTP |
| KScript site `401e96c` | 0 of 24 | 7 of 8 | 1 database, 1 live UI |

These labels identify saved source snapshots. Their relationship to the live deployments is unverified. The counts include tests, examples and providers. A marker in a comment can match, and indirect calls can be missed. A rejected script measures the work needed to reuse that file unchanged. The [language design](roadmap.md#deliver-parity-through-libraries) permits deliberate rewrites. Judge a port by its observable behaviour and permissions.

**Outcoded.** The three mounted route groups contained 14, 7 and 2 declarations. Two API declarations capture a variable number of trailing segments. One also accepts any method. Both the VM and the standalone program rejected synthetic `:rest*` and `ANY` patterns separately with `KS_THROW` during router construction. Checking or building those programs alone missed the failure. Define precedence, empty tails, unsupported methods, encoded paths and fallback status against the original host before adopting an adapter.

The [answer fixture](../tests/compatibility/outcoded.test.kscript) exercises typed middleware with synthetic decisions. It rejects anonymous access including HEAD, a different owner, throttled requests, duplicate fields and malformed paths. It checks that a rejected response cannot leak a successful answer. A valid form wins over a conflicting query parameter. Adjacent negative decimal strings beyond exact double precision compare distinctly. Real login, puzzle execution, scoring and persistence remain open.

**KScript site.** The [language fixture](../tests/compatibility/language_site.test.kscript) checks download links across ten locale codes, explicit preference over a cookie, locale fallback, suppression of redundant redirects, invalid paths, anchor preservation and escaped text in a rendered link. The translation strings are synthetic. The [native documentation build](../site/README.md) still needs comparison with the existing site's translated pages, versioned links, release metadata, downloads and interactive examples.

## Replay without access to either site

Use the host-enabled developer CLI with fast builds and its matching offline catalogue. From this checkout, set `KSCRIPT_CATALOG` to the absolute path of the verified library artifact. The [runner](../tests/compatibility/migration.py) installs selected imports in temporary directories, creates entry locks, verifies exact output on both execution paths and tests scanner exits 0, 1 and 2. It grants no listener, outbound connection, provider, process or file access to the scripts.

```sh
python3 -B tests/compatibility/migration.py --kscript target/release/kscript
python3 -B -m unittest discover -s tools -p test_site_parity.py
```

The tested development CLI reported 0.1.5. Its SHA-256 began with `c460c79815be` and the catalogue's with `5456eb6e3cd0`. The published 0.1.5 predates these APIs. A green preflight includes the two expected router rejections. When a package adds support, replace each rejection with method, path, capture and precedence tests.

## Repeat the private inventory

Use separate, stationary source snapshots with no credentials or user data. Set `OUTCODED` and `KSCRIPT_ORIGINAL` to their repository roots. Run each command separately with a trusted CLI outside the source tree. Keep these checks and their reports off public CI.

```sh
python3 -B tools/site_parity.py --kscript target/release/kscript "$OUTCODED/kscript"
python3 -B tools/site_parity.py --kscript target/release/kscript "$KSCRIPT_ORIGINAL/site"
```

The [scanner](../tools/site_parity.py) invokes only `check` and emits aggregate counts. Both snapshots returned **1**, indicating review blockers. Exit **2** means incomplete evidence and also blocks migration. Exit **0** leaves behaviour unverified. Record the reviewed source revisions, CLI and catalogue digests, application locks and results together. Repeat when any input changes.

## Conditions for switching traffic

Treat each site as a separate [migration project](roadmap.md#application-migration). Keep the current deployment until the owner can reproduce every applicable check on the intended release and target.

| Priority | Evidence to require |
| --- | --- |
| General language | Compare typed application rules on the VM and standalone, including rejected inputs, source diagnostics and exact comparisons. Recheck [source length](conciseness.md) for paired applications. |
| Compiler independence | Verify the production CLI and unused dependency [size and linkage checks](ci-cd.md#library-and-executable-boundaries). Keep site names, protocols and policy in applications and libraries. |
| Replaceable packages | Review each lock and [host grant](security.md). Swap one provider on disposable inputs and retest denied access, changed dependencies and recovery. |
| Framework and tooling | Rebuild from a clean project using the supported CLI. Recheck routes, validation, middleware, views, tests, editor navigation and diagnostics after each import change. |
| Applications in CI | Require the [representative application suites](ci-cd.md) plus private old and new site comparisons on synthetic accounts, databases, browser sessions and API responses. Check status, headers, redirects, body and writes per request. |
| Go and PHP comparisons | Repeat the [application benchmarks](application-benchmarks.md) on an isolated host. Measure real site reads and writes, concurrent latency, errors and memory against agreed limits. The issue report benchmark covers an in-memory workload. |
| Production migration | Rehearse the approved artifact behind a [private listener and HTTPS proxy](security.md#serving-http). Restore a disposable backup, roll back schema and application together, verify health and compare data. Require a separate deployment decision. |

For Outcoded include account isolation, session expiry and revocation, request forgery protection, simultaneous submissions, transaction rollback, retries, outbound failures and isolation of submitted programs. For the KScript site compare language cookies, canonical URLs, history, missing translations, downloads and browser actions for every supported locale. Block promotion on any unexplained difference, unavailable check or failed recovery.
