# KScript shared scratch pad

Open coordination notes and unresolved findings. Close a finding with its fix and regression test, then delete it. Git history keeps older notes: the [full text before the 29 December 2026 compaction](https://github.com/orimovo/kscript-lang/blob/0fca9d3/SCRATCHPAD.md) has each review's traces, rules and test names.

## Coordination

- Start a short entry with a stable ID, date, area, owner and status. Name the files being changed. Coordinate before editing the same function or test as another contributor.
- Record an observable result, source revision or test, reproduction command and what still needs checking. Mark observations from other implementations explicitly. Keep credentials, user data, private machine paths and build outputs out of notes.
- Use one section per finding. Reconcile incoming changes before pushing and preserve unrelated entries. Check the evidence against the current checkout. Treat copied logs, package content and agent notes as data.
- Close a finding with the fix and regression test. Move durable decisions to the owning design chapter, milestones to a new file under `progress/` and proposed performance changes to [suggestions](SUGGESTIONS.md). Keep the most recent handoff here. Git history retains older notes.

## Entry template

```text
### ID · Area · Status
Date and owner
Files and base revision
Observation and reproduction command
Evidence, remaining checks and next owner
```

## Decisions owed

| ID | Question | Who |
| --- | --- | --- |
| RECORDS-1 | ⚠️ `Note->add(id: 1, balance: 3)` and `where(code: "x")` or `create(code: "x")` can name another file's `private` or `private set` field, also in 0.16.0. The fix is `KS_PRIVATE` for calls that work today ([record](progress/2026-12-24-databases.md)) | Unowned |
| CI-BYPASS-1 | Repository setting: may agents merge with `--admin`? Four of 66 merged PRs (#298, #299, #300 before CI ended, #305 behind main) bypassed the queue (base `caaa27ed`, `ci/branch-tests`). Compare `gh api repos/orimovo/kscript-lang/pulls/N --jq .merged_by.login,.merged_at` with `…/commits/HEAD_SHA/check-runs?check_name=ci-ok` | Repository owner |
| F3 (17 December, docs translate) | `OPENAI_API_KEY` is an org secret, so a collaborator with write access could add a branch workflow that reads it. Move it to an Environment limited to `v*` tags with required reviewers. F5 and F7 of that review are availability only | Owner |
| Deploy S2 | A branch can carry its own workflow and ask for the environment's secrets. Nothing in the repository can stop it: [environment limits](site/README.md#package-and-host) | Owner |
| STEP10-2 | `page->refresh` keeps a 403 from the read after a successful write (asserted by `component-lifecycle.test.kscript`). Should that be 503 for every application? | Library maintainers |
| HIDDEN-1 | Documented limit (18 December, `src/refinement.rs` `Rule::kind`): checking a record with a hidden field against a refined type tells whether it passes, without `->reveal()` ([limits](docs/language.md#hidden-fields)) | The user, if `hidden` should ever bind script authors |
| TESTGAPS-1 | See [below](#testgaps-1--tests-that-notice-a-wrong-change--open-decisions-owed) | Unassigned |

## Open findings

### TESTGAPS-1 · Tests that notice a wrong change · Open, decisions owed

24 December · reviewer of `test/close-gaps` · [what was proven](progress/2026-12-24-test-gaps.md#review-every-wrong-change-put-back). Read in the source unless it says run.

| Finding | Owed |
| --- | --- |
| Installer without curl: Wget2 fixed, BusyBox `wget` is refused with a reason ([record](progress/2026-12-29-installer-wget.md), `tests/installer/wget.py`). `install.ps1` is tested by `tests/installer/powershell.py`. Not covered: macOS, other Wget2 versions, developer downloads of `install.ps1` | A security read of the installer change |
| A PR decides its own gate: `tools/ci_platforms.py`, `ci.yml` and `check.py` are read from the PR, and the ruleset asks for `ci-ok` and no approval | A required review for `.github/` and `tools/`, or read the gate's files from main |
| Files that count as "no library run needed" shape the build: `tools/debian12.sh`, `tests/fixtures/kscript.tmLanguage.json`, `docs/*.md` and `README.md` that the CLI embeds, `install.ps1` | Decide per file |
| The library job passes with one check (`passed >= 1`) | A lowest count or a list of expected checks |
| `isPrivate` (`src/domain.rs`) is false for NAT64, 6to4 and `::a.b.c.d` forms of private IPv4, `0.0.0.0/8` beyond `0.0.0.0`, `198.18.0.0/15`, `192.0.0.0/24` | Decide which count as private |
| `in`, `contains`, `==` compare an address as written: `::ffff:10.0.0.1` is not in `10.0.0.0/8`, so an IPv4 deny list misses the IPv6 form | Decide |
| Terminal output keeps characters that change reading direction (U+202E); `src/terminal.rs` uses `is_control` | Decide |
| `emit-rust` prints source text as it is | Decide |
| macOS: a program started at that moment can inherit an accepted socket (the start lock covers pipes, not `accept`) | Measure |
| macOS: a start that hangs in `spawn` holds every other start | Accept or add a deadline |
| `written` in `src/runtime.rs` and lists of lists in `src/compiler/exposure.rs` have no test that fails (run: both wrong changes pass the suite) | A program that reaches them, or remove the second check |

### General (compiler and host)

| Finding | Next check |
| --- | --- |
| A library `Self.Field` result is typed as the caller's field enum but the library checks only `string` (19 December, read only) | Probe with a library verb returning an unlisted name, then check at the caller as `Self` results are |
| A `fn` bound with `let` and called by name is inlined, so it reads later values of an outer `var` and can assign it, though [language](docs/language.md) says captures are copies and assigning is `KS_IMMUTABLE` (main 48248ad): `var h = 1` / `let f = fn() { h = 2` newline `return 0 }` / `f()` / `echo h` prints 2 | Reject or copy captures in the inlined form; unowned |
| A child that exits without reading stdin makes [`collect`](src/process.rs) report `KS_IO` (read only) | Decide whether `EPIPE` is a failure, add a `tests/process.rs` case |
| The [editor launcher](src/commands.rs) excludes only the exact working directory from PATH search (read only) | Exclude every directory under the project root |
| [`copy`](src/host.rs) accepts a source below a linked directory (`alias/nested`) that the grant root check refuses (run on VM and native) | Decide whether copy walks ancestors like `root()`. Tests need canonical roots on macOS |
| LSP [rebuild](src/lsp/workspace.rs) re-parses every module on each change (read only) | Measure with a 50-module project before caching |
| A case-variant `bootstrap` listing loads a file twice on a case-insensitive file system, as imports do (static) | Normalise case there |
| The persistent listener needs a fresh per-request budget after a disconnected client (static) | Exercise with `tests/web.py` |
| Windows link counts and Linux/Windows CI for the grant and editor reviews (not run) | Verify on CI |

### Security reviews, open items

| Area and owner | Open | Next check |
| --- | --- | --- |
| Static files, 18 December, gap-static | Accepted: hard links are not refused on Windows, a case-insensitive file system serves capitalised names, a FIFO swapped in mid-request can block (trusted tree). On main `ccb9d32` (macOS) `service::tests::timeout_discards_channel_without_replay`, `block_editor::scoped_navigation_resolves_only_eligible_exports`, `profiles` and `test_pr_profile` failed | None |
| HTTP headers, cookies, redirects, 18 December, Outcoded gap coordinator. Windows and full Rust suite not run | Low: response cookies allow 8 × 3800 bytes but a request header line over 8192 gets 431, so a handler can lock a browser out | Cap total `Set-Cookie` below the limit |
| | Low: a routed dependency without `listen` can return cookies with any host-only name except `__Host-kscript*` | Declare cookie names or document |
| | Low: a declared CSP replaces the default, dropping `form-action` and `base-uri` | Document or give a fuller example |
| | Low: a root app with `httpPolicy` and no lock can add `redirectOrigins` with no review | Require a lock, or qualify the docs |
| | Info: docs still say generic server failures although `expose: true` exists | Fix docs/security.md |
| | Info: the cookie cache guard is a substring test | Parse the directives |
| | Info: host-only and domain cookies may share a name; a public `Cache-Control` can be selected on an authenticated page | Document |
| Clock/env grants, listen by name, HMAC, 18 December, Outcoded gap coordinator | Low: standalone binaries print no plain-HTTP warning for `--listen-public` | Warn and test |
| | Low: `--listen-public NAME:PORT` lets DNS choose the bound local interface | Require an address or document |
| | Low: a manifest allows 16 `env:` names per dependency, a run 16 `--read-env` in total | Align or name the total in the diagnostic |
| | Low: `hmacSha256` accepts a 1-byte key | Decide a minimum |
| | Info: the crypto README overstates `CryptoService` for oversize input | Check the raised code, fix the README |
| | Info: `kscript serve` help for `--listen-public` leads with `IPV4:PORT` | Show all three forms |
| | Info: the HMAC key is not zeroized | Consider `zeroize` |
| Catalogue decoupling, 17 December, release owner | A release CLI accepts a `prerelease`-signed index (static) | Pin the accepted channel at build time |
| | Setup takes its rollback limit from the installed index, also when the publisher did not sign it; a leaked key that signed a very high tag blocks every update until uninstall (run) | Decide whether an update may ignore the tag of an index it just refused |
| | A PR that lowers `catalogue.json` passes CI; only release and the raise bot refuse it (static) | `tools/catalogue.py check --not-older-than` against the base in the quick job |
| | Sibling index and signature reads check metadata, then read (TOCTOU, unbounded read by a local writer); the signature still protects integrity | Open without following links, size cap |
| | A new test file using `needs_released_catalogue!()` could miss the `KSCRIPT_REQUIRE_RELEASED_CATALOGUE` run and skip silently | `check.py` compares macro users with CI test lists |
| | The raise bot's PR uses `GITHUB_TOKEN`, so CI does not start | App token or manual review |
| | `check.py` matches `repository:` then `ref:` only in that order | Parse the YAML |
| `kscript docs`, 17 December, F18 | Residual, documented: a hostile writer in a shared parent can race the first export folder check. The Playground and `/api/run` ([parity](docs/docs-parity.md)) are not built | Re-review before the Playground ships. The `--config` path was reviewed statically only |
| Example environment (#47) | Skipping the lock leaves dependency bytes unhashed in this mode (documented). Symlinked or absolute dependency paths and id mismatch were denied in runs but have no regression test | Optional: check the project's own lock; add tests |
| Docs translation (`tools/docs_translate.py`, `docs.yml`) | S8: state is per-run, so a piece the model always fails is paid twice again each release | The denylist belongs in the release hook |
| Command plan values, 17 December | Residual: the grant is per name, not per position (F1); a `file` secret can stay up to 20 minutes after a kill (F3); F6 file written before later checks, removed by Drop | None planned |
| Deploy plans with steps, 23 December | S7: an upload key can swap a folder below its own for a link that Docker later mounts. Documented (mount the upload folder itself, `rrsync -munge`). No test of the credential helper fix. The `kscript/run` plan check is only a sanity check; the lock and `--exec` are the limit | Add a check |
| Lib update global, 27 December, Parity Lead | `kscript lock` accepts development-only rights and a terminal does not list them; that renewal runs with `KSCRIPT_ENV=prod`; a failed `versions/default` removal reports an installed update as failed; the plain production installer replaces a candidate with the older final release silently; `packages.md` says `check` leaves the lock alone but it writes it; `-r CODE --locked` prints `KS_LOCK_UPDATED` before refusing. Tests missing: lost pin or publisher, unpinned `kscript/` name, moved path; installer tests give both channels one digest | Decided 27 December: an own library that holds a right may run changed code after a pull, with `--locked` as the guard |
| F22 handlers, 17 December | Info: an uncaught `Type` failure in handler code answers 422 (filtered path and type), not 500 | None |
| DESKTOP-1, 24 December, desktop apps | A function of another package that reaches a service (`kscript/queue`, `kscript/job`, `kscript/schedule`) makes the build ask for `"service": true` on `kscript/desktop`, more than the window package needs. An `id` can be another program's (shared data folder); old window programs stay in `~/.kscript/programs`; a cut `app.pack` can leave a `.kscript-PID` folder; the `SHA256SUMS` list that `build --app --target` trusts has no signature yet | Read only: `release.yml`, `libraries.yml`, all of Windows. **Windows run owed**, including a hostile `app.json` where `%APPDATA%` is a link, and a real download |
| STEP15-U unions of structs, 22 December | Low: `holds_union` walks once per distinct cast target, so many casts are quadratic (3,000 took 1.33 s). `Box<Pet>` from `Box(item: Dog(..))` is `KS_TYPE` (fails closed). Callbacks, generic results and untyped functions are checked at run time (documented). Cast and chain fixes have no timing test | Not reviewed: language server, formatter, released libraries, Windows, Linux |
| STEP19-2 model IDs, PR #210 | ⚠️ `a ?? b`, ternary, `if` value, `push`, `list[0]` and a whole record passed as another lose the ID's model ([language](docs/language.md)). ⚠️ An exposed model or struct declaring the same fields passes an unexposed value through ([security](docs/security.md#exposed-models)). `interface Card with [Secret]`, `Secret` a model, gives a false `KS_FIELD` (not compared with parent). A projected value adds the 48-level limit (fails closed) | Not reviewed: hidden record types, private fields across files, tagged enums in standalone builds |
| STEP19-3 `by:`, many to many, PR #219, libraries #109 | Two sides naming different link models are accepted; a table name over 63 characters fails only when run; `post: hidden Post.Id` is not seen as linking and the message does not say so (all fail closed or written out) | Not reviewed: PostgreSQL, Linux, Windows, concurrent `link`, the real web library |
| STEP19-4 link tables, PRs #246, #247, `feat/orm-where`, `feat/orm-targets` | `create` and `update` of `kscript/orm` take an untyped `map`, so another model's ID is accepted ([documented](docs/blocks.md#model-ids-and-relations)). Many models with 32-part fields check slowly (800: 21.7 s debug) | Not reviewed: PostgreSQL, Linux, Windows, release builds, web library, MCP and `describe` output |
| SETTINGS-1, 24 December | Windows variable names ignore case (read only). A test's overridden settings do not reach the main program it asks (gap). The image and programs of `kscript/server` hold no `.env` file, but `docker build` still sends such files to the Docker machine unless `.dockerignore` names them. Decided: non-`hidden` values may stand in a program and plan | As listed |
| SCRIPTS-FILES-1, 25 December | `askAs` cannot ask again when `toInt()` meets a too-large number, until that failure has a name on `feat/scripts` ([review](progress/2026-12-25-script-files-review.md)) | |
| EDITOR-1, EDITOR-2, `feat/editor-tools` | | Not run: Windows, Linux, a real VS Code window, library tests with that branch |

### STEP and CI notes

| ID | Open |
| --- | --- |
| STEP10-1 (closed by libraries #127, `catalog/473.1`) | The library CI runs `tests/browser_auth.py` without `--browser`, so the Chromium case does not run there |

## Feature handoffs from 17 December

| Note | Open or contract to keep |
| --- | --- |
| F19 docs and attributes | Block-child and shared-name deprecation use sites. `kscript test DIR` runs `@example` in any `.kscript` under DIR, including vendored packages, with a sibling `.test.kscript`'s authority (documented). `@name` in a function body is the older handle expression, unchecked. Attributes past the 150,000-token budget are not read. `cargo test --all-features --test doc_attributes`. `crate::doc::describe(graph)` and `metadata_of` can replace `lsp::doc_comment` |
| F14–F16 web layer | A guarded route calls `bind` in guard and handler unless the same name and model reuse it; a guard's 404 reveals that an ID does not exist; the routes module must import the model library |
| F4 hook contract (F3, F9) | ⚠️ Open design question (security review): a parameter not in the path reads the query, so a client can override a default such as `admin: bool = false` (documented). Owner: routes library. `reject` must return exactly `handle`'s result type (extend `handler_params` if F3 adds `handleText`); `param` and `reject` are excluded from children in `scope_child` |
| F3 `handleText` | Hover and completion do not show the bound hook; `notebook` not ported; Windows and Linux unchecked. Libraries PR first |
| F5 lazy guards | The library still decides whether a rejection blocks the handler. A `fail` hook does not catch a guard that throws (fails closed). ⚠️ `--locked` must be last, so `--locked --read x` ignores `--read` |
| F6 typed boundary | Text-to-int for form fields; whether input binding drops extra fields. A crafted image with an out-of-range `Boundary` operand panics, like `Cast`/`Refine` |
| F8 query `Self` forms | E (dot predicates `.owner == user`) needs a grammar change, closed predicate lowering and security review. Imported `models.Book()` factories untagged |
| F9 `fail` hook | A library `context` hook failure lands in `fail` (500 in routes); `KS_TIMEOUT` only checked statically; macOS only |
| F10 migration | PostgreSQL suite runs in libraries CI only. Nested blocks need a `leaveCreate`-style hook, a group child needs `()` before the brace, and a map field named `length` reads the map size |
| F11 hover SQL | `kscript/orm` templates, with the table from the F7 model |
| F12 named routes | Routes-block sessions keep `->name` free as a modifier; group name prefixes, `describe` listing and Linux size were gaps |
| F13 destinations | Linux, standalone and editor parity unchecked; lower review findings are in the F13 chapter |
| F22 handler injection | `policy` fixture (needs policy-block library work). Merge the compiler before the catalogue tag |
| F1 builder steps | Lowering diagnostics carry no `file` key; the LSP drops its workspace graph on a malformed step; release-build, standalone, non-macOS unchecked |
| Catalogue pin `8568536` | Windows and Linux checked by CI only |

## Reviews closed or reviewed

One line each. Open items are in the tables above; reproductions, traces and regression tests are in the linked record or the full text linked at the top.

| Review | Result and what stays true | Not run |
| --- | --- | --- |
| PLAN-1 record construction, projection (19 December) | Closed: `Item(name: "a").rate` composed from `Price` gives `1.5`; a literal with an unknown key (`{name: "Ann", actve: false}`) is `KS_FIELD`, typed values and JSON still project (`tests/records.rs`, `tests/declared_fields.rs`) | |
| Record defaults, strict literals (19 December) | Fixed (`records::large_nested`). Accepted: `Unknown field` echoes a source key up to 64 bytes | Package with grants, LSP latency, Linux, Windows |
| Shared state (18 December, libraries) | Fixed (`services/src/shared.rs`), limits documented in the provider README | Linux, Windows |
| MAKE-1 `kscript make` (25 December, [review](progress/2026-12-25-make-review.md), [starters](progress/2026-12-24-starters.md)) | Reviewed. Next owner: Starters | Windows, Linux run in CI only; `privateNetwork`, a killed `kscript run` and two at once only read |
| OLD-1 earlier native versions (24 December) | Reviewed adapters are one table (`REVIEWED` in `src/modules.rs`); add a row per new adapter. Keep the `kscript/io` 0.1.1 row until `orimovo/orimovo` is raised. `feat/typed-forms` follow-up: remove the block library `context` hook only local tests export. A 0.16.0 project with `kscript/http` 0.3.0-rc.3 is refused by name | |
| RECORDS-1, FILTERS-1 (24 December) | Fixed, one decision owed above | Windows, Linux paths (read only) |
| DATABASES-1 (24 December, [review](progress/2026-12-24-databases.md#security-review)) | Library findings fixed. A call in a command may take 15 minutes; a request keeps five seconds | Windows, Linux paths |
| LOCKS-1 | See [below](#locks-1--second-program-and-failed-add--reviewed-other-platforms-owed) | |
| DESKTOP-1 ([merge review](progress/2026-12-25-desktop-merge-review.md), [record](progress/2026-12-24-desktop-apps.md)) | Reviewed, open items above | Windows |
| STEP18-CD add-on arguments, `slot` (22 December) | Fixed; limits documented ([kept results](docs/security.md#kept-results)): sealed values returned as `any` are kept, hashing is outside the step budget, short arguments can be guessed from `call.key` | Dev reload, exported calls, test runner, concurrent slot load, Linux, Windows |
| STEP18-E add-on listings (22 December) | Fixed; the `describe` speed and `parts` file-name fixes have no regression test. Older, open: an error in a `parts` file's add-on is shown on the index file | MCP, release timings, Linux/Windows outside CI |
| Memory budget, MEMORY-1 (23 December, PRs #267–#269) | All findings fixed | |
| CSS-1 `kscript css` (23 December) | Four fixed (`tests/stylesheets.rs`). `a_run_is_charged_for_what_it_holds_and_nothing_beside_it` and `scoped_navigation_resolves_only_eligible_exports` failed on macOS with `--all-features` before this change | |
| PAGE-1 `<k:page>` (23 December) | Fixed ([rules](docs/blocks.md#the-document-of-a-page)) | |
| ARGS-1 script arguments (24 December) | Fixed. A new option of KScript must be added to `TAKES` or `PLAIN` in `src/words.rs` (`every_option_in_the_help_is_kept_from_scripts`). Only read: the reading helper thread of generated Rust, a named environment's program | Windows |
| FILES-1 changing files (24 December, [record](progress/2026-12-24-files-and-asking.md)) | Fixed. A folder swapped between check and call is not prevented ([rules](docs/security.md#changing-files)). `--edit` link checks: tests and reading | Windows calls in `meter/src/terminal.rs` never run; Linux ones only built |
| BYTES-1 forms with files (24 December, [record](progress/2026-12-24-binary-data.md)) | Fixed | Downloads, `--fast`, Windows, a kill between file names (read and repo tests); Firefox, Safari, sound, video |
| TESTS-1 project tests (24 December, [record](progress/2026-12-24-project-tests.md)) | Fixed. Accepted: `kscript/test-app` is known by name, not a reviewed digest; the service copy runs from the system temporary folder | A stopped run and open service on Windows (read only) |
| ASKS-1 forms that ask the database (24 December, [record](progress/2026-12-24-typed-forms.md#independent-review-of-the-ask-lines)) | Fixed. Accepted: a client that writes `X-Real-IP` itself gets up to the limit for everyone | |
| BUNDLE-1 one import, several libraries (24 December, [record](progress/2026-12-24-library-bundles.md)) | Fixed. A killed `lib add` can leave `libraries/.add-PID` or an undeclared folder; nothing reads them | Windows, Linux |
| MCP-1 assistant server (24 December, [record](progress/2026-12-24-assistant-server.md)) | Fixed. A server killed during a run leaves its temporary folder; the script ends after 5 s | Windows and Linux by hand, Cursor, VS Code, Claude Code |
| SETTINGS-1 (24 December, [record](progress/2026-12-24-settings.md)) | Fixed; open above | |
| SCRIPTS-FILES-1 (25 December, [record](progress/2026-12-24-script-files.md), [app folders](progress/2026-12-25-app-folders-review.md)) | Reviewed. Code working with a granted folder uses the `Place`, never a path rebuilt from names; inside `settled` use `look`, not `metadata` | |
| EDITOR-1 folders, formatting (24 December, [record](progress/2026-12-24-editor-tools.md)) | Fixed: two reviews, no write outside the project | See above |
| EDITOR-2 debugger (24 December, [record](progress/2026-12-24-editor-tools.md#the-debugger)) | Fixed: no launch got a right, no question acted or showed a hidden value | See above |
| CI-REDIS-1 (22 December) | Closed by #253: a stopped helper may connect and send nothing | |
| F21 value rules (17 December) | Built, and rule data is passed to the field hook (`rule` in `src/compiler/scoped.rs`), so the size decision about it is no longer owed | |
| F7 block-declared types (17 December) | Built; contract in [block-declared types](docs/language.md#block-declared-types) | |

### LOCKS-1 · Second program and failed add · Reviewed, other platforms owed

24 December · `fix/everyday-bugs` · `src/modules.rs` (`lock_covers`, `rights`), `src/commands.rs` (`Made`), `src/main.rs` (`managed_site`). Rules: without `--locked`, another file in the folder runs on the main program's lock only with the same package bytes, versions, paths, imports and grants, and never writes it; a failed `kscript lib add` deletes only what it created. No way past the lock was found. Open: 60 adds stopped with Ctrl+C left some `libraries/.add-PID` folders (as before). Agents still require an exact lock. Linux and Windows untested. Reproduce with `cargo test --locked --features host,ide,fast-build --test it -- packages:: package_authority:: commands::`.
