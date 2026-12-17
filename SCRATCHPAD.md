# KScript shared scratch pad

**17 December · F21 value rules (owner: F21 session, `feat/value-rules-0e3f92`).** Touches `refinement()` in `src/syntax.rs`, the typed block property parse (`Username(unique)` flags ride in `Child.modifiers`), `field_type` in `src/compiler/scoped.rs`, `Rule.fold` in `src/refinement.rs`, the image format (one more `u32` per rule: image bytes change) and `src/editor.rs` rule completion. F20 should avoid those. Open: rule data for `CHECK` needs about 1,920 bytes and is 808 over the 2,100,000 budget; a decision is with the parent. Size now 2,098,888. Owner: F21 session.

**17 December · F19 docs and attributes (owner: F19 session, `feat/doc-attributes-e53357`).** For F18: `crate::doc::describe(graph)` and `metadata_of` give per-symbol `docs`, `examples[{title, code}]`, `deprecated{use}`, `see`, `category`, `experimental`, `internal`, `throws`, `parameters[{name, docs}]`, `members`. It is compiled for `lsp` and `testing`. F18's `comment()` can call it instead of `lsp::doc_comment`. For F17: only `src/syntax.rs` (parser) changed in production code, not `src/compiler/*`. Size +2,400 bytes. Open: block-child and shared-name deprecation use sites. Run `cargo test --all-features --test doc_attributes`. Independent review (17 December, static + executed): fixed with regressions in `src/doc.rs` tests and `tests/doc_attributes.rs`: quadratic hover in the LSP (docs now indexed once per document, exact-start lookup, so locals no longer inherit docs), `doc` slicing a contract part with the entry's text (now `Module::own_statements`), a non-parsing example file passing silently, uncapped parameter docs. Open, documented: `kscript test DIR` runs `@example` in any `.kscript` under DIR, including vendored packages, with the authority of a sibling `.test.kscript` (no extra grants, same lock and pin checks); `@name` inside a function body is the older handle expression and is not checked; attributes past the 150,000-token budget are not read.

**17 December · catalogue decoupling · security review.** Branch `feat/catalogue-decoupling-c63f16`, kscript-libraries `feat/catalogue-release-by-tag` and `feat/libraries-on-lang-main`. An independent review (executed unit tests, a 60,004-case Rust/Python range fuzz and an `option_env!` probe; the rest static) found nothing high. Fixed with regressions: an empty `KSCRIPT_CATALOGUE_PUBLIC_KEY` now means no key, and release checks the variable's form. A non-ASCII key no longer panics (`catalogue::tests`). Setup drops an index the staged CLI did not verify. `dist.py` refuses the fixture catalogue. The Python range port now matches the compiler on i64 overflow, `\x1c`-`\x1f` and UTF-8 length (`tests/compiler_range_cases.txt`). Owner: catalogue decoupling session until merged, then release owner.

| Open finding | Evidence | Next check |
| --- | --- | --- |
| No CI job builds the CLI with a test key, so the signed `Catalogue::load` path runs only in unit tests | Static | Add a job: build with a throwaway key, sign a fixture, run `--verify-libraries` on good, unsigned, foreign-key and tampered-tag catalogues |
| A release CLI accepts a `prerelease`-signed index | Static | Pin the accepted channel at build time |
| A PR that lowers `catalogue.json` passes CI. Only release and the raise bot refuse it | Static | Run `tools/catalogue.py check --not-older-than` against the base branch's file in the quick job |
| Sibling index and signature reads check metadata, then read (TOCTOU, unbounded read by a local writer). The signature still protects integrity | Static | Open without following links and read with a size cap |
| A new test file using `needs_released_catalogue!()` could miss the `KSCRIPT_REQUIRE_RELEASED_CATALOGUE` run and skip silently | Static | Have `check.py` compare macro users with the CI test lists |
| The raise bot's PR uses `GITHUB_TOKEN`, so CI does not start on it, and `pin` runs without the key | Static | Use an App token or review manually. Pass the key once provisioned |
| `check.py` matches `repository:` then `ref:` only in that order | Static | Parse the YAML |

**17 December · F18 `kscript docs` · security review.** Branch `feat/docs-command-e94064`, libraries `feat/docs-library`. An independent review (executed against a dev build and the 8 `tests/docs.rs` cases; export race static) found nothing high or medium. Sound: HTML escaping, link allow-list (local, `#`, https), 127.0.0.1-only bind with Host check, route and export path checks, renderer sandbox (no echo, host calls, adapters or undeclared imports), size caps, absence from production. Owner: F18 session until merged. [Parity inventory](docs/docs-parity.md): Playground and `/api/run` are not built yet and need their own review.

| Finding | Evidence | Status |
| --- | --- | --- |
| Search JSON broke on a control character in a chapter label | Executed | Fixed. Core strips controls from chapter text, `json()` escapes. Library test `testSearchIndexIsInertJson` |
| A library slug outside `[a-z0-9-]` made export throw | Executed | Fixed in `catalogue::library_names` |
| A slow client held the sequential server | Executed | Fixed. One 5 s deadline per request |
| Request head check ran after the end-of-headers search | Executed | Fixed. Length first. `server_listens_on_loopback_and_checks_host_and_path` |
| Export folder checks and writes were separate (TOCTOU) | Static | Narrowed. Directories are 0700 and files use `create_new`. A hostile writer in a shared parent can still race the first check. Residual, documented |
| `--quickstart` passed bidi and format characters | Executed | Fixed. `plain()`. `quickstart_strips_terminal_control_characters` |
| Relative links in library doc comments pointed at kscript-lang | Executed | Fixed in the library. `testOnlyLocalAndHttpsLinks` |
| No test for a declared `kscript/io` dependency | Executed | Fixed. `renderer_cannot_depend_on_a_reviewed_host_adapter` |

The reviewed design changed after this review: chapters are embedded in the CLI (no catalogue `assets`, so no production manifest change), and `--config` with `files` copies a folder into the export. The config path was reviewed statically only: unknown keys, `https:` or local URLs only, a 64 KiB JSON file, no links or dotfiles in `files`, at most 512 files and 4 MiB each. `tests/docs.rs` `config_accepts_known_keys_and_copies_files_without_links` covers the refusals. The site builder reads only its own checked-in assets. Re-review before the Playground ships.

**17 December · F14–F16 web layer (owner: F14–F16 session, `feat/live-components-policies-05c0f1`, libraries `feat/live-components-policies`).** `handler_params` in [scoped.rs](src/compiler/scoped.rs) now takes a `Site` (handler or lazy guard) and binds block-declared models through `Book->bind(text)`; `lazy_guard` fills a declared guard's extra parameters before calling it. A guard's reject loads its scope before clearing locals (regression in `tests/model_binding.rs`). `expr` tags a zero-argument model factory call (`Book()`, `models.Book()`) with its model, so F8 `Self` forms work inside functions. Security review: guard parameters read the query (high, fixed with a `pathParam` hook, path-only); orm `bind` ignored uuid and slug keys (fixed). Open: a guarded route calls `bind` twice (guard and handler); a guard's 404 reveals that an ID does not exist; the routes module must import the model library. Size +10,400 bytes (2,055,048, musl `--no-default-features`, local rust-lld). Libraries PR first, then repin.

**17 December · F4 hook contract (for F3, F9).** F4 binds `param` and `reject` inside `handler_reference`. After F9: each reject tail is emitted inline, runs after `Unguard`, and so never reaches `fail`; a `param` hook or default that throws does reach `fail`. ([scoped.rs](src/compiler/scoped.rs)) through the existing `fixed_hook` (exported, `self: S` first, no optional params). Contract relied on: `reject` must return exactly the `handle` hook's result type, and its call replaces `handle`'s on the same stack slot before the shared exit jump. If F3 adds `handleText`, keep one result type `R` for `handle`, `handleText`, `finish` and `reject`, or extend the `reject` check in `handler_params`. `param` and `reject` are excluded from children in `scope_child`. Owner: F4 session. Open (security review, design): any parameter not in the path reads the query, so a client can override a default such as `admin: bool = false`. Documented in language.md. Decide whether `kscript/routes` should restrict query binding to declared names or annotated parameters. Owner: routes library. ⚠️ Size after F4: 2,044,648 bytes (+6,976 against main 2,037,672), 55,352 under the 2,100,000 budget. Measured 17 December with `--no-default-features` musl release. Image opcode 49 is `Parse`; 48 is reserved for F6 `Boundary`.
**17 December · F12 route index (open, decision pending).** [F12](docs/elegant-blocks.md#f12--route-index-decided-a-bare-words) recommends a program-wide index built by a link pass from `->name(x)` with literal paths, read by the LSP from the same graph. It adds one routes hook, `modifyName(self, name: RouteName)`, beside F3/F4/F9's `handleText`, `param`, `reject` and `fail`, and shares `KS_ROUTE_PARAM` with F4. Routes-block sessions (F3, F4, F9): keep `->name` free as a modifier. Owner: F12 session (`feat/f12-named-routes-163097`).

**17 December · F3 `handleText`.** Independent review: no type bypass. Fixed from it: refined and native text now count as text, and return order no longer picks the hook. Open: hover and completion do not show the bound hook, `notebook` is not yet ported (needs F4), and Windows and Linux are unchecked. Routes needs this compiler: a routes 0.3.0-rc.1 `lib add` on an older compiler fails on string handlers. Handoff: libraries PR first, then this one.
**17 December · F6 · catchable typed boundary · compiler and libraries.** Branch `feat/f6-typed-input`. Adds `Op::Boundary` as image opcode 48 in [image_codec](src/image_codec.rs). ⚠️ F4 (`feat/f4-param-hook`) also takes 48 for `Parse`: whichever merges second renumbers to 49. `runtime::boundary` and `refinement::locate` are reusable for F4 record parameters. `Rule` gains `name` (serialised in images and native source). `catch … => return value` parses as `E::Unary("return", …)` and compiles only as a binding's handler. Size: the CLI embeds runtime source text for native builds, so comments in `runtime.rs` and `refinement.rs` cost bytes. [build.rs](build.rs) now packs those six sources like `values.rs` (byte-identical output). Static musl CLI: main 1,989,448, branch 1,983,112. Independent review (executed on VM, native and image): no fatal code becomes catchable and no input text reaches `err`. Fixed from review: `locate` re-validated per level (about 15× cost per failing request), now one pass. A map literal's field refinements were fatal inside the catch, now one boundary. Accepted: `KS_OVERFLOW` from input conversion is catchable at the boundary. A crafted image with an out-of-range `Boundary` operand panics, like `Cast`/`Refine`. Open: text-to-int for form fields (decide with F4), whether input binding drops extra fields. Owner: F6 session until merged.

**17 December · F8 · query `Self` forms · prototyped (C + D + G), E next.** Owner: F8 session, branch `feat/f8-on-f7` (merged with main after F7 #18). A `self` export may use `values: Self`, `column: Self.Field` and `Self`/`Self?`/`Self[]` results, bound to the model that started the chain (`Book->where(owner: o)->sortBy(.id)`). Files: `src/compiler/queries.rs`, `bind_call` and `expr` in `src/compiler.rs`. Run `cargo test --locked --test queries`. Open: E (dot predicates `.owner == user`) needs a grammar change, a closed predicate lowering and a security review. Imported `models.Book()` factories are not tagged yet. The production CLI budget is now 2,100,000 bytes. Owner: F8 session.
**17 December · F5 lazy guards review.** Independent review executed guard denial, throws, unmatched routes, ordering, grants, lock drift, step and recursion limits on the VM, image and native build. It found a group parameter named `use` or `failure` silently taking the guard (handler ran unguarded) and stacked duplicate `use:` labels. Both now fail with `KS_SIGNATURE` and `KS_DUPLICATE` in [lazy guards](tests/lazy_guards.rs). Open: the library still decides whether a rejection blocks the handler (unchanged trust). A library that forwards a `function` parameter as a guard fails closed with `KS_GRANT`. ⚠️ `kscript run … --locked --read x` ignores `--read` because `--locked` must be last (fails closed, easy to misread as a grant bug). The F9 `fail` region wraps only the handler, so a guard that throws is not caught by `fail` (fails closed, uncaught). Pre-existing failures on main, unrelated: `service::tests::timeout_discards_channel_without_replay` and `tools/test_pr_profile.py` gate test. Owner: compiler (F5).

**17 December · F10 · migration blocks (libraries `02ae8ae`, repin pending).** Adds `kscript/migration` and `sql.dialect()` in `kscript/sql` 0.1.0-rc.3. The SQLite service now allows `printf`, because ADD COLUMN calls it. Finding: nested blocks (`create("t") { … }` inside a block) need a `leaveCreate`-style hook and a group child needs `()` before the brace. A map field named `length` reads the map size, so use another name. The block name `sql v1 { … }` idea was dropped for this design. Open: PostgreSQL suite runs in libraries CI only. Owner: libraries.
**17 December · F7 · block-declared types · contract for F8.** Owner: F7 session, `feat/f7-block-types-5e8c87`. A library opts in with `field(self: S, name: string, type: FieldType): S` and exports `interface FieldType { name: string, nullable: bool, refinement: string?, default: any }`. A top-level `alias Book(...) { id: int, title: Title?, days: int = 0 }` with a capitalised name then declares `interface Book` and `enum Book.Field` in its module (exported with `export alias Book`). Spellings: `Book`, `Book.Field`, `models.Book`, `models.Book.Field`, the value `Book.Field.title` (local only) and bare `title` where `Book.Field` is expected. Files: `src/modules.rs` (`block_types`), `src/compiler/scoped.rs` (`field_type`), `src/compiler.rs` (dotted local types). F8 can rely on `M.Field` as an ordinary enum type. A function or route handler can read a script-level `Book`: a non-exported block also lowers to a private zero-argument factory `fn Book()`, called where `Book` is unbound (`model_factory` in `src/compiler.rs`). No dependency on phase B: the lowering touches no `handle`, `param` or `fail` code. Run `cargo test --locked --test typed_blocks --test contracts`.

**17 December · F13 destinations (open, owner: F13 session).** Catalogue pin `de13ac7` (kscript-libraries `feat/f13-deploy-destination`, merged with `3b8812b`) supersedes `3b8812b`. It bumps docker to 0.3.0 and fly, kubernetes, server and systemd to 0.2.0. Libraries CI pins compiler `730c3dd`, so `tests/destinations.py` is not wired into it until that pin includes F13. The production CLI grows by 3,008 bytes (local musl build). `link_builders` in `src/modules.rs` now also lowers `to:` destinations. Check for overlap before editing it. An independent review (executed and static) found nothing blocking. Lower findings are in the F13 chapter. Linux, standalone and editor parity remain unchecked.
**17 December · F9 hook contract.** `fail(self: S, err: map): R` binds when the selection is first built in [`block_child`](src/compiler/scoped.rs), with `R` equal to `handle`'s result. The guard wraps `handler_reference` and `handler_body`, so F3 `handleText` and F4 `param` conversions run inside it. F4 must call `reject` before a conversion can throw, or the failure answers 500 through `fail`. `fail` is reserved in `scope_child`. An independent review executed fatal codes (`KS_DIV_ZERO`, `KS_STEP_LIMIT`, `KS_VALUE_LIMIT`, cast `KS_TYPE`, `KS_ASSERT`, `KS_GRANT`), guard balance, nested blocks and `fail` throwing, on the VM and standalone. It found nothing blocking. Open: a library `context` hook failure lands in `fail` (500 in routes), `KS_TIMEOUT` was only checked statically, and only macOS was tested. Owner: F9, with F3 and F4 to confirm.

**17 December · catalogue pin `8568536`.** Libraries #2 and #3 bumped 30 package versions, including `kscript/run` 0.4.0 and `kscript/lsp` 0.3.1. Rebuild local catalogues at that ref. Older ones fail `lib add` and the lsp version checks. Open: Windows and Linux were checked by CI only.

**16 December · contradictions resolved.** All 33 rows landed on `fix/language-contradictions`. Row 2 closed on `feat/function-values` with a runtime `function` value. Independent review executed grant, arity, recursion and capture cases on the VM and natively. Open: the grant check treats every function value as reachable from every library `Apply`, so a granted closure anywhere makes a generic library `apply(f)` fail to lock (fails closed). A per-flow analysis would need value tracking. Owner: compiler. ⚠️ The libraries owner must migrate packages that use `->length()`, zero-argument `->count()`, `string + number`, `&&`/`\|\|`/`!`, native `->contains` text search, a reversed range or a lowercase type name, then rerun the paired catalogue tests. Libraries migrated in kscript-libraries#1 (`0d7a1a7`, pinned) and `kscript/lsp` 0.3.0 shows warnings. Owner: compiler and libraries.

**16 December · AUDIT-1 · full-language audit.** Fixed and covered: symlinked grant roots and copy sources with a trailing separator, the stale periodic-loop sample after a caught exception, the DAP launch panic on deferred methods, formatter line breaks, member error spans, literal TAB, the minimum integer, money-shaped bindings, `.Test.kscript` imports and LSP positions past a line end. Regressions are listed in [progress](PROGRESS.md). Language decisions are resolved in [contradictions](docs/contradictions.md#resolution). Owner for the open items: compiler and tooling. An independent reviewer executed 41 grant-root spellings, a 360-script loop sweep and the native handler reset, and found five defects in the first draft. All five now have regressions.

| Open finding | Evidence | Next check |
| --- | --- | --- |
| A child that exits without reading stdin makes [`collect`](src/process.rs) report `KS_IO` | Read only, not reproduced | Decide whether `EPIPE` on stdin is a failure, then add a `tests/process.rs` case |
| The [editor launcher](src/commands.rs) excludes only the exact working directory from its PATH search | Read only | Exclude every directory under the project root |
| [`copy`](src/host.rs) accepts a source below a linked directory, such as `alias/nested` or `alias/nested/..`, which the grant root check refuses | Executed by the independent reviewer on the VM and natively. Unchanged by this work | Decide whether copy walks ancestors like `root()`. macOS temporary paths pass through the `/var` link, so the tests need canonical roots first |
| The LSP [rebuild](src/lsp/workspace.rs) re-parses every module of the graph on each change | Read only. The whole-graph check that follows dominates | Measure with a 50-module project before caching trees |
| 20 tests in the CI feature run (`cli`, `commands`, `connect`, `io`, `projects`, `service_workers`) return `KS_TEST_ONLY` with a local catalogue built before the assert rule | The same 20 fail at the unchanged revision | Rebuild the catalogue from the pinned libraries revision and rerun |

**17 December · named builder steps review.** An independent review of [`link_builders`](src/modules.rs) reproduced a stack overflow. About 700 listed steps aborted `kscript run --plan` and `kscript check`, because the lowering skipped the parser's 48-link chain limit. It now reports `KS_SYNTAX`. The [builder tests](src/compiler/builders.rs) cover 48 and 49 steps. The review executed checks showing that the lowering adds no target, call, capture or lock change beyond hand-written `fn build`. Open items: lowering diagnostics carry no `file` key, the LSP drops its workspace graph on a malformed step, and the release-build, standalone and non-macOS paths are unchecked. Owner: F1 in [elegant blocks](docs/elegant-blocks.md#f1--children-for-kscriptrun).

**16 December · test boundary and provider review.** Independent review checked production imports through test helpers, uncalled functions, embedded assertions and malformed authentication replies. The LSP ignores URI query strings and fragments when deciding test status. [Assertion tests](tests/assertions.rs) and [protocol tests](tests/lsp.rs) cover the boundary. The HTTP, Redis and TCP adapters have new reviewed digests. The libraries owner verified 17 mock providers, and the paired compiler rejected ten missing or altered adapter files with `python3 -B tests/adapter_integrity.py /path/to/kscript /path/to/kscript-libraries-v1.json`. Regenerate application locks after reviewing the new package versions. Keep the release catalogue paired with the compiler. Windows and Linux still need CI verification.

**16 December · library command review.** The [registration code](src/tool_commands.rs) validates scope and package identity. Existing global command snapshots retain their original filenames on refresh. [CLI tests](tests/commands.rs) exercise conflicting short names and stale Chrome registration. The [installer tests](src/chrome.rs) cover non-UTF-8 homes, linked files and changed installations. The verified 30.1 fallback applies only to a registered Chrome 0.1.0 library in an offline catalogue. The release owner still needs live Windows and Linux Chrome checks.

**16 December · deferred method review.** The reviewer reproduced a policy invoking a more privileged callback through a local helper. [Grant checking](src/compiler/scoped.rs) now rejects it at lock time. The reviewer verified both denial and matching explicit grants. Run `cargo test --locked --features host,fast-build --test typed_blocks --test package_authority` for transitive permissions, forged maps, stale locks and bounded recursion. [Runtime tests](src/values/tests.rs) cover hidden capture limits, execution identities and invalid slots. The release owner must pair the policy, routes and IDE catalogue with the new compiler.

**16 December · library-defined block review.** Independent review reproduced `onReady` and `OnReady` reaching the same export from two declarations. `->Use` could also resolve to `modifyUse`. [Hook binding](src/compiler/scoped.rs) now requires the canonical lowercase initial. [Regressions](tests/typed_blocks.rs) cover both cases, non-ASCII diagnostic offsets, private handler references, changed locks and a handler in an unselected branch that lacks host authority. Run `cargo test --locked --features host --test typed_blocks`. The paired libraries' `libraries/kscript-routes/tests/plans.py` passed five locked VM and standalone fixtures on macOS with private loopback. The release owner must pin the paired catalogue after publication.

**16 December · managed launch review.** Reordering an explicit filename after the environment selector could run project steps. The [launch regression](tests/projects.rs) now checks both argument orders and rejects a positional file revealed by removing lifecycle grants. The [generator checks](tests/make.rs) also cover a linked library parent. Reload compares the verified application lock and entry source. The preview includes service requirements and grant names. The conversion suite checks a duplicate CSV header without data rows. Verified with disposable executables and loopback only. Real provider images and non-Linux shutdown remain unverified.

**16 December · named launch review.** The reviewer reproduced a second `--env` reaching the profile parser, an absent registry falling through to main and a setup returning another target’s name. [Command tests](tests/commands.rs) now reject all three. The reviewed launch path uses one planning deadline for inherited setups, validates required names before preview and keeps configuration values out of the preview. The [site test](tests/projects.rs) serves a locked default API on an ephemeral loopback port. Environment files supply presence checks only. No process inherits their values through this mechanism.

**16 December · scoped block review.** The [command tests](tests/commands.rs) cover ambiguous directory stems, reserved options, package identity collisions and scoped handlers that need local slots. Package installation already rejected the same-name application fixture. Discovery additionally matches the direct import to the selected manifest. The [host tests](src/system/tests.rs) check that a planning deadline cannot extend an existing budget. On Linux, `tests/provider_dispatch.py` in the libraries checkout exercised all 17 plans against private executable fixtures. The SSH receivers now bound input time and local state reads. Docker tests cover environment names that control the invoking process. Redis and Valkey credentials can still appear in container metadata. The provider owner must assess those risks before any real use. No live deployments were tested.

**16 December · profiling.** Keep the symbolised Cachegrind binaries in separate build directories. Use the same fixture bytes and Rust toolchain on both sides. The [profile comparison](docs/performance.md#pull-request-profiles) records function counts for diagnosis and gates the per-process total. Runtime, memory and size checks continue to use the original release settings. Review workload and threshold edits together.

**16 December · release ownership.** Use [Cut release](docs/ci-cd.md#cut-a-release) on main for the compiler. The version helper keeps six pins in five files aligned. A dry run changes only the runner checkout. If a live cut fails after tagging, inspect the release and both refs before choosing a new version. The catalogue is released independently.

**16 December · paired release checks.** Build the libraries against compiler `f3aecfe`. Use the same catalogue in the mock installer download and in both archives' test environment. The earlier mock contained HTML 0.2.2 while the developer archive contained 0.2.3. The paired run passed. Use distinct `CARGO_TARGET_DIR` values for concurrent host and default suites. Both suites execute `debug/kscript` by path and a concurrent host rebuild replaced the default binary in the process permission test. It passed on its own and in the full isolated default run. Recheck the [application benchmarks](docs/application-benchmarks.md) with the performance owner before site migration.

**16 December · package and application review.** The independent Linux review checked all six [host delegations](src/modules/grants.rs), including ungranted calls, extension and block calls and changed locks. Run `cargo test --locked --features host --test package_authority --test typed_blocks` and the library adapter integrity test against the same catalogue. A host delegation requires a lock. The older service wrapper option alone still permits an unlocked run when the lock is absent. Use `--locked` for deployment. Packages with the same permission can access the same runtime resource. The application owner must review the selected provider and every wrapper. Keep the lock and the compiler's adapter hashes paired.

**16 December · size regression.** Embedding runtime unit tests in emitted Rust sources pushed the static build over budget when typed blocks landed. Separating [value tests](src/values/tests.rs) and [host tests](src/system/tests.rs) restored the limit. The release owner should run both targets in [CI](docs/ci-cd.md) whenever adding runtime code.

**16 December · HTTP-3 · platform recheck.** In [the macOS job](https://github.com/orimovo/kscript-lang/actions/runs/49776675820/job/153349272342), `replies_flush_even_with_unread_input_and_preserve_frame_boundaries` saw a connection reset on read. Outside Linux the host now half-closes the write side and discards up to one frame of immediately available trailing data using the original deadline. The regression covers responses below, at and above one frame. The helper test bounds the server read if nonblocking mode regresses. Rerun `cargo test --locked --features host --bin kscript system::tests` on each platform. This does not guarantee delivery to a disconnected client.

**16 December · TLS-1 · checked on Linux.** [The provider workflow](https://github.com/orimovo/kscript-libraries/blob/a410017/.github/workflows/libraries.yml) runs the isolated HTTPS test with an ephemeral CA and checks that one test actually ran. The normal Rust suite skips it. Reproduce with `cargo test --locked --release --manifest-path services/Cargo.toml -- --ignored --exact client::tls::https_certificate_validation` from the libraries checkout. The test confirms one trusted POST and four TLS refusals. No production CA override was added. [Deployment limits](docs/security.md#https-and-certificate-failures) include certificate revocation and publicly reachable plaintext listeners.

**16 December · LSP-2 · reviewed.** A multiply linked source in a selected project could also name an external file. The Unix LSP excludes such graphs and rechecks edit targets. The extension checks the link count again before returning the edit. A nested source can be parsed before exclusion. Keep working directories stationary and grant only trusted folders. Recheck with `cargo test --locked --features host,ide,debug --test lsp` and `python3 -B tests/ide/check.py /path/to/kscript --editor` in the libraries checkout. The Linux regressions pass for links inserted before indexing, after indexing and after the server reply. Native Windows link counts need separate review.

**16 December · package review · DIST-2.** The earlier catalogue pin paired a stale editor with a development kit missing application packages. `ecd309f` updated the pin. Rebuild both profiles, then run `python3 -B tests/installer/smoke.py --dist dist`. The Linux developer archive contains matching editor and application assets and the production upgrade removes them. Recheck the [size and dependency boundaries](docs/ci-cd.md#library-and-executable-boundaries) whenever the host or catalogue changes. Keep the static CLI below its current budget.

**16 December · editor and agent review.** [Packaged checks](https://github.com/orimovo/kscript-libraries/tree/7850ce6/tests/ide) cover Make when only a subfolder is open, linked imports and trust loss. `tests/agents.rs` reproduced an unclosed fence after an existing generated block. The refresh now stops before writing. Updates stage each file and replace it by rename. A late filesystem failure can leave a mixed generation. Rerun `kscript agents` then `kscript agents --check`.

**16 December · platform fixtures.** `tests/cli.rs` resolves the test temporary root to avoid following a linked /var component on macOS. `tests/make.rs` separates the invalid byte-name test from the symlink test because APFS refused the fixture with error 92. Keep linked destination refusals on all Unix hosts. Catalogue tests exercise both sides of the developer VSIX budget with valid ZIP files.

**16 December · generator and distribution review.** Review reproduced linked paths, malformed projects, ambiguous currency names, flag-like directories, a non-UTF-8 root and partially written starter failures. Regressions live in `tests/make.rs` and `tests/projects.rs`. The root function and DAP regression cases are in `tests/entry.rs` and `tests/debug.rs`. The developer-only VSIX size cap is 128 KiB for the two editor views and original art. Production does not install the VSIX.

**16 December · recovery and templates.** `tests/installer/uninstall.py` checks alpha, beta and RC markers. `tools/test_docs_site.py` simulates failed promotion and rollback, leaving the old site recoverable. The locked site uses kscript/html 0.2.1. Its multi-attribute test rejects a text placeholder after an attribute inside the same tag. Native Windows registry and macOS verification belong to hosted CI.

**16 December · declaration review closed.** Reproduce with `cargo test --locked --features host,debug,ide,mcp,fast-build --test refinements --test commands --test lsp`. The compiler records statement origins for contract files. Editor overlays refresh hashes and spans before validation. The independent review prompted negative tests for private enums, interpolation, annotation completion, repeated strings, duplicate credentials and component dispatch. The HTTP adapter requires both reviewed part hashes. Keep the release compiler and library catalogue paired. The IDE 0.2.1 VSIX passed FlowIDE desktop host checks on Linux with CLI 0.1.5 and catalogue 15.1, without a graphical session.

This file is the handoff between contributors working in different checkouts. Read [progress](PROGRESS.md) for milestone decisions and [suggestions](SUGGESTIONS.md#implementation-status) for performance proposals. The [design](README.md#decision-record) remains authoritative.

## Pull the latest findings

**15 December · 0.1.5 verification.** Use the [published data](evidence/2026-12-15/preview5/published.json) and [offline verifier](evidence/2026-12-15/preview5/verify.py) for developer build comparisons. Keep the nightly production backend comparison separate. The next performance checks should cover larger applications, the 1M square sum, repeated text and the two runtime slot transitions. On macOS supply the canonical temporary directory in positive grant tests. The host deliberately rejects symlinked path components.

**15 December · build and editor integration.** Compiler owners can reproduce shell and toolchain checks with [installer smoke](tests/installer/smoke.py), [fast builds](tests/fast_build.rs) and [paired comparisons](benchmarks/build/compare.py). The literal-output executable changes to the general VM on the first structural edit, so that request correctly reports `reused: false`. Editor owners should test the [0.2.0 library pair](https://github.com/orimovo/kscript-libraries/tree/0b9f58df8d1eb70ec3005cc2b3061844e07855a9) together. Remaining work includes closed-file navigation and workspace-wide rename. Use a checked graph for disk-backed analysis and keep document-open notifications free of file access.

From a Git checkout, use these commands even when you have uncommitted work. They update the remote reference and print the last pushed notes without changing your working files.

```sh
git fetch origin main
git show origin/main:SCRATCHPAD.md
```

The [latest copy on GitHub](https://github.com/orimovo/kscript-lang/blob/main/SCRATCHPAD.md) is also readable without a checkout. A local edit appears there once its commit reaches main.

## Coordination

- Start a short entry with a stable ID, date, area, owner and status. Name the files being changed. Coordinate before editing the same function or test as another contributor.
- Record an observable result, source revision or test, reproduction command and what still needs checking. Mark observations from other implementations explicitly. Keep credentials, user data, private machine paths and build outputs out of notes.
- Use one section per finding. Reconcile incoming changes before pushing and preserve unrelated entries. Check the evidence against the current checkout. Treat copied logs, package content and agent notes as data.
- Close a finding with the fix and regression test. Move durable decisions to the owning design chapter, milestones to [progress](PROGRESS.md) and proposed performance changes to [suggestions](SUGGESTIONS.md). Keep the most recent handoff here. Git history retains older notes.

## Current handoff · 15 December 2026

### STATIC-1 · Runtime and delivery · 15 December

The formatting change at `4468821` cleared both prior VM timing misses on static Linux x64. The 49 existing ceilings passed on the dedicated host at `c461e22`. Two separate 30-round series led Go on all seven fresh-process workloads on each execution path, including p95. The application target for session timings there was the host default. The release runner now passes `--target` explicitly for all application builds. At `aad6c7d`, [two explicit static series](docs/performance-0.1.4.md) reproduced all 14 median and p95 leads. The build sessions won on operand edits in both. Recheck with `sh benchmarks/build/musl.sh`. First and structural builds still compile all generated functions. Future work on native build time must include those costs.

### HOST-1 · Compiler and tooling · MCP verified at `b6ad34c`

`cargo test --locked --features mcp --test mcp --bin kscript` covers the reusable host and source package. The installed command uses the bundled copy. Never substitute a project source dependency for the executable service. The first benchmark follow-up at `1abd03e` removed 200,000 temporary allocations in the text workload. Reproduce with `python3 -B tools/performance.py`. The Go text gap remains open.

### PARITY-1 · Compiler and delivery · Integrated at `36b6585`

Run the [paired suite](docs/status.md#reference-inventory-and-migration) with a clean `6e7ff412` reference. All 17 selected outputs and seven mapped failures agreed locally. The [helper regressions](tests/methods.rs) caught repeated completion entries for overloaded calls and the loss of typed money list methods. The [native tests](tests/native.rs) cover item limits, depth and overflow. Preserve the 32-byte value ceiling. The live installer fetched the pinned public revision into a disposable Linux directory and ran the versions example. The delivery owner should test signed distributions separately from these source installations.

### WAVE-2 · Parallel implementation · Integrated on Linux

The milestone owners delivered the inventory, completion, copy controls, graph inspection, UUID support, issue policy example and preview rehearsal. See [progress](PROGRESS.md) for tests and remaining work. The coordinator verified all 41 Linux budgets with `python3 -B tools/performance.py`. The performance owner should retain the [trial and follow-up](docs/performance.md#what-changed-ram-and-time) when investigating the remaining 6.2% native interpolation cost and the 6.5× time for a million square calls compared with Go.

### PKG-2 · Developer tools · Verified locally at `4ddac12`

The package and CLI owners added [labelled selection](docs/packages.md#choose-libraries-by-label), project precedence and a separate formatter. Run `cargo test --locked --test labels --test environments` and `cargo test --locked --features mcp,fmt --test formatter --test profiles --test mcp`. Parallel builds using the same target directory can replace the CLI with a different feature set mid-test and cause `KS_FMT_UNAVAILABLE`. Run feature sets sequentially or give each a separate `CARGO_TARGET_DIR`. All profiles passed in isolation. The delivery owner should verify tool absence in signed distributions. The HTTP owner should measure [server memory and latency](docs/performance.md#tooling-and-server-footprint) once a real server exists.

### GC-1 · Runtime and compiler · Verified on hosted platforms

[Hosted CI](https://github.com/orimovo/kscript-lang/actions/runs/49576324740) passed on Linux, Windows and macOS at `7d4ae87`. The compiler now clears dead local references on branch and loop exits and reuses frame slots. See [scope tests](tests/scope.rs) and `e631e06`. The [lifetime stress case](examples/bench/gc.kscript) creates a list and a map on each of 100,000 iterations. Both execution paths reported 200,000 objects created, 200,000 reclaimed, two live at peak and zero after teardown. Aliases remain valid across returns. Reproduce with `cargo test --locked --test gc --test scope`. Profile cyclic structures before adding mutable object references. The current graphs are immutable.

### PKG-1 · Package resolver and compiler · Fixed in `05b7d74`

A 44-byte caller using an imported email default reported an invalid span of 113–122 in the caller. The offsets belonged to the library. The compiler now validates the signature in the declaration file and maps valid default instructions to the caller's expression. Run `cargo test --locked --test language imported_`. The [compiler](src/compiler.rs) and [language tests](tests/language.rs) own this finding.

### PKG-2 · Editor and resolver · Fixed in `05b7d74`

A changed export was offered by [completion](src/editor.rs) even though `run --locked` rejected the dependency with `KS_LOCK_DRIFT`. Export and argument suggestions now check existing locks and imported signatures. Completion for local declarations remains available. Reproduce with `cargo test --locked --test language`.

### CALL-1 · Call binding · Fixed in `05b7d74`

A dynamic false in a string choice group reached the cast before the absent-value check. The call binder now handles a computed false before converting a choice value. Compare `pick(add: false, remove: "y")` with `pick(add: missing(), remove: "y")` when `missing()` returns false. Preserve [group semantics](docs/language.md) for null, true, conflicts and absent groups. [Regression tests](tests/choices.rs) also verify ordinary boolean parameters. Run `cargo test --locked --test choices`.

### PERF-1 · Performance · Verified on Linux x64

The [bounded formatter](SUGGESTIONS.md#1-write-interpolated-values-into-one-bounded-string) passed the release gate at `0a00251`. The previous version failed five allocation checks locally. Run `python3 -B tools/performance.py` and `python3 -B evidence/2026-12-15/check_release.py`. The [process comparison](docs/performance.md#process-comparison) points to checked integer loops and function dispatch as the next profiling targets. No Rust web measurements yet.

### TYPE-1 · Compiler, runtime and tooling · Verified locally

At `82d6acf` the [example](examples/refinements.kscript) emits one dynamic `Refine` operation. A folded handle converted to a custom string used to retain the handle representation, causing `KS_FIELD` on `.length`. The compiler now emits the normalised base value. [Tests](tests/refinements.rs) check conversion, transformed values and isolation between same-named declarations. Run `cargo test --locked --test refinements`.

The [typed benchmark](benchmarks/types/README.md) reuses each validated value ten times. See [measurements and limitations](docs/performance.md#reusing-validated-types). The next compiler investigation should profile checked integer and text operations against the same Go fixture. The tooling owner should measure cold and incremental builds separately before setting a throughput target.

### PERF-2 · Compiler and runtime · Verified locally

At `f0e50ed`, `LocalField` borrows its receiver and `index` builds errors lazily. [Paired observations and peer results](docs/performance.md#earlier-comparison-with-go-and-system-php) include a reduction of 310,000 allocations on the typed VM workload. Run `python3 -B evidence/2026-12-15/check_competition.py`. The [regression test](tests/refinements.rs) covers direct and computed receivers, nullable access, Unicode and invalid indexing. The next backend investigation should test checked scalar locals and call overhead. The build probe shows the opportunity to reuse compiled runtime support.

### F17-1 · Compiler, routes · Closed (feat/app-bootstrap)

17 December. The guarded-prefix check could not be made sound (`prefix: "/"`, `:param`, labelled or computed paths still answer under the prefix). Decision (user): per-file guard scope, like a Laravel middleware group, and the check is gone. Regression: `route_files_join_one_program_block_on_both_backends` in `tests/app_bootstrap.rs` denies every route in the guarded file and none in the other. Documented in the F17 section of the elegant-blocks chapter and in the language chapter. Still open: a case-variant listing loads one file twice on a case-insensitive file system, as imports already do.

## Entry template

```text
### ID · Area · Status
Date and owner
Files and base revision
Observation and reproduction command
Evidence, remaining checks and next owner
```

### RELEASE-1 · Distribution and libraries · Preview candidate

Use `kscript` for the installed command. The release workflow builds separate archives for each supported OS, CPU and profile. `python3 -B tests/installer/smoke.py --dist dist` expects the two prebuilt local archives. Test both upgrades and rejection of a replaced formatter. The developer profile includes the offline `new --web` starter. Its pinned KScript sources come from the [libraries repository](https://github.com/orimovo/kscript-libraries/tree/781bc90cc0a58404fab9196d4865ac130428cf48). The language has one script format. The old XML translation prototype was discarded.

### Native distribution and developer tools

- Source packages, test cases and the VS Code client belong to kscript-libraries. The library build produces a reproducible VSIX. Keep it out of Git and out of the CLI. Package it only with developer tools. Verify the archive against the reviewed digest in CI and before invoking the editor and never let a project replace the executable used to install extensions.
- Keep every new host operation gated in both the VM and generated programs. The persistent listener needs a fresh per-request budget even after a disconnected client. Exercise the actual application with `tests/web.py`. The debugger rejects programs that require host operations.

### PROVIDERS-2 · Compiler and packages · 15 December 2026

Named extension dispatch now checks the receiver declaration. `cargo test --locked --features host,ide,debug,mcp --test commands --test extensions` verifies the provider chain, CLI registration and a child executable with explicitly selected variables. Review [the project entry](examples/deploy/environments.kscript) before running any real deployment. Deployment tests use a disposable stand-in. The Docker handler belongs in the upstream library. Keep the command host independent of provider names.

### IDE-2 · Distribution · 15 December 2026

The [library build](https://github.com/orimovo/kscript-libraries/actions/runs/49614539612) discovers `ci/build.sh` in each package. The IDE build matched the pinned SHA-256. Run `python3 -B tools/builds.py ide --output target/editor` in the libraries checkout. Copy the verified result into the language checkout's ignored target directory for local packaging. A production install contains no VSIX. The Windows bootstrap now uses the system SHA-256 implementation.

## Catalogue cutover · 15 December

The compiler checkout should contain no package copies. CI consumes the upstream catalogue action at `181216a`. Set `KSCRIPT_CATALOG` to an absolute verified catalogue path for development tests. A managed installation only uses its own files. Updating protocol or application code belongs in the library repository. Changes to privileged adapter bytes also require deliberate review of [compiler permissions](src/modules.rs) and the [installer rejection tests](tests/installer/smoke.py).

For application migrations, run the [aggregate scan](docs/status.md#site-migration-check) on a private checkout. Keep site data out of fixtures. The library repository has an independent localized HTTP example. Its routes use restricted ASCII paths. Test the application-specific paths and service grants separately before approving a migration.

## Loop and validation measurements · 15 December

The changing-index and dependent arithmetic controls found large gaps hidden by fixed-period inputs at `f1acd64`. Keep both controls when evaluating optimizer changes. Reproduce with `python3 -B benchmarks/agent.py --samples 30` after a production build. Run the series twice and check output on every launch. A result from `benchmarks/build/reuse.py` excludes setup and is an experiment only.

For the independent HTTP library candidate, use [catalog/12.1](https://github.com/orimovo/kscript-libraries/releases/tag/catalog/12.1) and verify its checksum before a worker run. The ordinary install still selects the stable libraries. Performance follow-up belongs to the runtime and compiler maintainers. The next gap to investigate is dynamic refinement in a nested loop.

The 0.1.3 candidate addresses the nested validation case. See [VM checks](src/vm/nested.rs) and [standalone tests](tests/native_text.rs). The clean release revision passed both dedicated series and the platform matrix. See the [report](docs/performance-2026-12-15.md). Treat cache research as a separate build experiment. The [integer-edit probe](evidence/2026-12-15/operands.py) is tied to the emitted code from `c5538c6` and deliberately rejects structural changes.

## Linux target decision · 15 December

Keep the published GNU/Linux installers. The [static build experiment](benchmarks/build/musl.sh) passed the size check with ThinLTO and improved Linux peak RSS. VM interpolation and mixed formatting exceeded their budgets twice. Native interpolation exceeded its budget on the second run. The runtime owner should profile the join buffer, allocation and byte copies before reconsidering. Preserve the ceilings and error ordering. The [measurement record](docs/performance-2026-12-15.md) separates dedicated machine comparisons from the local budget checks.

## 16 December · authorization checks

The security review caught a false local binding being compiled as a true flag. The [language](tests/language.rs) and [LSP](tests/lsp.rs) regressions cover the binding and rename, and the HTTP suite exercises a denied private route on the VM and standalone. The [service](src/service.rs) test covers a stalled provider and fresh channel without replay. Authenticated notebook tests now replace and restore the identity store while retaining application data. Keep the compiler and library CI pins paired when changing reviewed contract digests. Signing requires an independently pinned tool.

**17 December · F11 query SQL on hover.** Decision A (library templates, `export const <verb>Sql: string = 'WHERE {match}'`) is prototyped in the [LSP](src/lsp/sql.rs). ⚠️ Under `lsp` only, the compiler now records `->verb` calls resolved to an imported `self` export, so hover and definition reach them. F8 owner: `{match}` reads named arguments that are not declared parameters, so `...match: Self` needs no change here. `.field` shorthand already prints as a word. Open: `kscript/orm` templates after F8, table from the F7 model. Owner: F11.
## 17 December · F18 docs deploy security review

Independent reviewer (separate agent, static review plus the offline tests). It found no way to widen grants or inject ssh options. Everything below was fixed unless noted.

| Sev | Finding | Result |
| --- | --- | --- |
| high | Destination variables print in Actions step headers | ✅ The four destination values may be environment secrets (masked), read as `secrets.X \|\| vars.X`. Use secrets in a public repo. Documented in site/README.md |
| med | Tag push runs the tagged workflow with the environment's secrets | ❌ Needs the user: restrict `docs-staging` and `docs-production` to `main` and protected tags, add a tag ruleset, disable self-review, keep these secrets at environment scope |
| med | Root-owned SSH key unreadable by the deploy, and left on disk | ✅ Owned by the runner user, removed in an `if: always()` step |
| med | Login and push happened before the settings were validated | ✅ `tools/docs_deploy.py preflight` runs first. Test: `test_preflight_fails_closed_before_anything_is_built_or_pushed` |
| med | Smoke test could pass against an old deployment | ✅ The image serves `/build-id.txt` (commit). The smoke test compares it |
| med | Earlier releases could drop silently when the previous artifact was missing | ✅ With an earlier successful run, a failed download or restore fails the build. The first ever run has nothing to restore |
| low | A ssh timeout printed a traceback with the host | ✅ Reported as `KS_DOCS_SSH` (libraries) |
| low | `docker logout` skipped on a failed push | ✅ Runs from an exit trap |
| low | `main` and tag runs deploy at once | ✅ Per-environment concurrency group, never cancelled |
| low | Redirects built from the Host header | ✅ `absolute_redirect off` |
| low | `apk add curl` unpinned. The checked executable is run from its path, not a private copy | ⚠️ Open, low. Pin curl or use busybox `wget` in the receiver check. Run from a private copy |
| info | No Permissions-Policy, HSTS (belongs on the TLS proxy) or timeouts | Open |

Not verified: the real-CLI denied-grant checks (needs a catalogue with kscript/docs-site, run locally and pass), the Docker build and read-only run, GitHub environment rules, the base-image digest (read from Docker Hub metadata, not pulled).
## 17 December · Library example environment security review (#47)

Independent reviewer, executed hostile projects plus static reading. No host access or out-of-project read found (grants, listen and service flags all failed `KS_GRANT` at runtime; nothing written).

| Sev | Finding | Result |
| --- | --- | --- |
| med | Relative import from an example could reach loose `.kscript` files anywhere in the project | ✅ Every loaded module must sit in the package or a loaded dependency. Test `a_relative_import_cannot_reach_loose_files_in_the_project` |
| low-med | A distant ancestor manifest silently supplied dependencies | ✅ The project must list this very package at its own path, else no environment. A library manifest above is not a project |
| low | A project listing another copy of the package tested the wrong code | ✅ Same check. Test for the copy |
| low | Malformed or nested manifests | ✅ Nested library falls back. A malformed project manifest still fails the run (closed) |
| low | Unrelated pin made every example fail `KS_LOCK` | ✅ Selection is read before the dependency filter |
| low | 64-dependency cap skipped the declared set | ✅ Checked first. Test |
| info | Skipping the lock leaves dependency bytes unhashed in this mode | ⚠️ Open and documented. Same as any unlocked graph. Optional: check the project's own lock |
| info | Missing cases: symlinked or absolute dependency path, id mismatch | Covered by the reviewer's executed runs (denied: `KS_IMPORT_PATH`, `KS_PACKAGE_ID`). No regression test of ours yet |
