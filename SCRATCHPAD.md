# KScript shared scratch pad

Open coordination notes and unresolved findings. Close a finding with its fix and regression test, then delete it. Git history keeps older notes.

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

### MAKE-1 · Files and routes written by kscript make · Reviewed

25 December · Starters · `feat/starters`. Files: `src/make/*`, `src/make.rs`, `src/compiler/scoped.rs` (`model_binder`, `block_child`), `src/compiler/records.rs` (`fill_new`, `leave_out_nulls`).

| Change to review | Rule it must keep |
| --- | --- |
| Words of the command become source text | Each is one name, field or path to the parser first. No word ends a declaration or starts another |
| A file of the user is replaced | Never through a link or outside the project, and only if it still holds the text that was read. All old statements stay |
| A copy of the project in the temporary folder | 0700, only `.kscript` files, `kscript.json` and `kscript.libs.lock`. Gone at the end and after Ctrl-C. The next command removes what a killed one left |
| `--add` | Only packages of a fixed list, only `listen` and `service`, and only after a yes or the flag |
| Locks are refreshed | Never with a new package, a new right or a package that differs from the lock |
| A model is bound through the file of its handler, or the one that declares it | The declaring file only in the application, whose rights are one set. A package reads its own model with the rights it was given, never without them |
| Routes for a model with a policy | Each asks it. A policy that lacks the function stops the command |
| Defaults for a struct in `create` | No `private` field from data, a hidden default stays hidden |

New projects and deployment files, also `feat/starters`: `src/make/app.rs`, `src/make/deploy.rs`, `src/local_service.rs`, one line of `load_call` in `src/modules/blocks.rs`; in kscript-libraries `kscript/server` 0.5.0 and `kscript/docker` 0.5.0.

| Try | Rule it must keep |
| --- | --- |
| `DATABASE_URL` in `.env`: other hosts, `@` twice, user info, a link, mode 0644, another owner | Only a database on a loopback address, only from a private file of this user |
| The password with quotes, `%`, `@` and `/` | In the settings with mode 0600, and in no error, log, argument or lock |
| `serve` with `--service FILE` and a waiting migration | Nothing is migrated |
| A target directory that is a link, has a file, or gets one during the command | Nothing of it is changed, and nothing half made stays |
| `server.Services`: a tag, sum, folder or store with other characters | Refused before a Dockerfile is written. No address can be a store |
| `docker(build:)` with `$` in the recipe | Compose fills in nothing |

New projects reviewed on 25 December, with programs of its own: [what changed](progress/2026-12-24-starters.md#second-review-of-new-projects-25-december). Next owner: Starters.

The rest was reviewed on 25 December: [what it found](progress/2026-12-24-starters.md#review-of-the-whole-branch-25-december). `privateNetwork`, a killed `kscript run` and two at once were only read, beside their tests. Services beside the project and mapped JSON, also `feat/starters`: `src/lifecycle.rs`, `src/command_env.rs` (`Files::mounted`), `src/make/deploy.rs` (`secret`), `src/make/sample.rs`; in kscript-libraries `remote/receiver.py`, `services/src/private.rs` (`password`), `services/src/storage/pg.rs` (`near`), `kscript/run` 0.9.0.

| Try | Rule it must keep |
| --- | --- |
| The receiver: `.secrets` or a file in it as a link, a folder, empty, 4,097 bytes, writable by others | Refused before a container starts, and nothing outside the folder is written |
| `secretFiles` with a name that the policy does not list, `../x`, or in `variables` too | Refused by the package and by the receiver |
| A failed release, a rollback and a second deployment | The password is the same, and in no plan, label, argument, state file or `docker inspect` |
| `databasePasswordFile` with a link out of its folder, two lines, a password in the address | Refused. The error names the setting only |
| `privateNetwork` with a name that has one public address, or that changes its address | Refused, and the address that was checked is the one that is used |
| `kscript run` with a secret that is not allowed, a killed process, two runs at once | No secret without `--pass-env`. The private folder is swept later |
| `make docker` where `.secrets` is a link or `.gitignore` does not name it | Nothing is written, and the note says what to do |
| `make type --sample` with keys that end a string or a comment | The key is data. The file parses as one struct |

Reproduce with the two commands in [the progress note](progress/2026-12-24-starters.md#checks). Executed on macOS with SQLite and PostgreSQL 17. Windows and Linux run in CI only.

Independent review, 25 December, on macOS. [Its progress file](progress/2026-12-25-make-review.md) lists each rule with its test, and what was only read.

### DESKTOP-1 · Windows and handler rights · Reviewed, Windows run owed

24 December, reviewed 25 December · Desktop apps · `feat/desktop-apps`. Files: `src/own.rs`, `src/programs.rs`, `src/service.rs`, `src/compiler/scoped.rs` (`check_deferred_grants`, `uses_host`, `RIGHTS`), `src/modules/locks.rs`.

| Change to review | Rule it must keep |
| --- | --- |
| `kscript/desktop` starts its program without a flag | Only that package, only the program with the digest in the catalogue, never a download in production |
| Functions of the application keep their rights when a package with `handlers` calls them | No other package gets a right through a function value |
| Functions of the window's package need no right from a library that calls them | They reach the window only |
| A packaged app: `src/app_build.rs`, `desktop=-` in `src/own.rs`, `Service::own` without a child, and `desktop/src/{app,opened,pack}.rs` in kscript-libraries | Rights come only from `app.rights`, never count for `kscript FILE`, and every program is checked before it starts |
| `kscript build --app --target` gets a runtime from the KScript release | Only the version of this command, and only with the digest in its `SHA256SUMS`. That list has no signature yet |
| `hostGuard` turns a failure into a value | Memory, the deadline and a lost program still end the run |

Executed on macOS: 15 ways to hand a library's file right to the window package, each refused at `kscript lock`. Guards in a service. Odd names, icons and paths with `codesign`. A lost window program, a cut download, 100,000 events in one window. Fixes and tests are in the [progress file](progress/2026-12-24-desktop-apps.md).

Read again after main went in, by somebody who made none of the choices: [what was attacked and repaired](progress/2026-12-25-desktop-merge-review.md).

Read only: `release.yml`, `libraries.yml`, everything for Windows. Not tried: a hostile `app.json` on Windows, where `%APPDATA%` is a link, and a real download.

| Left open | Effect |
| --- | --- |
| An `id` can be that of another program | The app shares its data folder. The build cannot know |
| Old window programs stay in `~/.kscript/programs` | Disk space only |
| A cut `app.pack` can leave a `.kscript-PID` folder beside the output | Disk space only |

Open: a function of another package that reaches a service, as in `kscript/queue`, `kscript/job` and `kscript/schedule`, makes the build ask for `"service": true` on `kscript/desktop`. That gives the window package more than it needs.

### OLD-1 · Code for earlier native versions · Reviewed

24 December · Compiler maintainers · `perf/drop-old-version-code`. Files: `src/modules.rs` (`REVIEWED`, `session_policy`, `view_plan`), `src/views.rs`, `src/view_html.rs`.

| Change to review | Rule it must keep |
| --- | --- |
| Reviewed adapters are one table: package, entry digest, digests of the other files | An adapter passes only with exactly the files of its row |
| `http.sessionSameSite` needs the reviewed `kscript/http` | Any other one is refused |
| One scan of the markup: the scan for views kept as data is gone | Everything that a compiled view refused is still refused, and in a component too |

| For another branch | What to do |
| --- | --- |
| `feat/settings`, `feat/binary-data` | Add a row to `REVIEWED` for each new adapter, in place of the lists that conflict |
| `feat/typed-forms` | Once it is merged, remove the `context` hook of a block library: only local tests export one |

| Kept on purpose | Why |
| --- | --- |
| The row of `kscript/io` 0.1.1 | `orimovo/orimovo` builds its native site with it. Raise that site first |

The review read the three rules above and changed each on purpose: a test now fails for every such change. A project made with 0.16.0 has `kscript/http` 0.3.0-rc.3 and is refused by name until it takes the current one.

Reproduce with `cargo test --locked --all-features --bin kscript -- views:: modules::`.

### RECORDS-1 · Records for a model library · Reviewed, one decision owed

24 December · Compiler maintainers · `feat/model-records`. Files: `src/compiler/records.rs`, `src/compiler/queries.rs`, `src/compiler/relations.rs` (`returned_instance`), `src/refinement.rs` (`broken`).

| Change to review | Rule it must keep |
| --- | --- |
| `Self` takes a value checked when run | No undeclared key, relation or `private` key reaches the library. Hidden stays hidden |
| `Self.Partial` takes a struct value | Untyped data never names a column |
| Two new rule terms in bytecode, `~field` and `^field` | They skip a rule only when that field is absent, or null for `~`. The compiler writes them only for `Self.Partial` |
| `Paged<Self>` | `KS_EXPOSE` for a page of an unexposed model |

| Review of 24 December | Outcome |
| --- | --- |
| Another struct's value set a `private` field through `Self.Partial` | Fixed. `another_structs_value_never_sets_a_private_field` |
| A misspelt parameter beside a record was called a second record | Fixed. `a_record_literal_is_as_strict_as_named_fields` |
| A `hidden list<Pin>` stopped with `KS_TYPE`, also in 0.16.0, except where a caught record held it | Fixed. `a_hidden_list_of_a_declared_type_is_checked_and_covered` |
| ⚠️ `Note->add(id: 1, balance: 3)` sets another file's `private` or `private set` field, also in 0.16.0 | Open, needs a decision: the fix is `KS_PRIVATE` for calls that work today |

Executed: every verb form over generated programs against 0.16.0, on the VM and as built programs. Read only: Windows and Linux paths.

Reproduce with `cargo test --locked --features host --test it -- model_records:: model_paths:: queries:: model_exposure::`.

### FILTERS-1 · Conditions and new records for a model library · Reviewed

24 December · Compiler maintainers · `feat/databases`. Files: `src/compiler/filters.rs`, `src/compiler/records.rs` (`filled`, `view`), `src/compiler/relations.rs` (`belongs_to`, `references`), `src/compiler/tables.rs` (`table_of`), `src/syntax.rs` and `src/modules.rs` (`rule` in a block).

| Change to review | Rule it must keep |
| --- | --- |
| `Self.Filter` gives the library a tree of field names and values | A name comes from the model in the source, never from data. No order or text test on a `hidden` field, no test on another file's `private` field |
| `Self.New` takes the fields out that the library fills in | An ID in data never reaches the library as part of the record |
| `FieldType.references` tells a library the table and key of another model | Only a table name written in the source |
| `rule` lines in a model block | Checked as those of a struct, on the VM and in built programs |

Executed: `cargo test --locked --features host,ide --test it -- model_filters::` on macOS, and `kscript/orm` on SQLite and PostgreSQL.

Independent review, 24 December, on macOS.

| Checked | How | Result |
| --- | --- | --- |
| Odd text, `LIKE` signs, NUL, empty and 201-value lists, null rules, brackets and `not`, on both databases | Run | Same rows on both. NUL is now refused on both |
| `where({})`, `findBy({})` | Run | Matched every row. Fixed in `kscript/orm`, `tests/storage-where.test.kscript` |
| A column the table lacks | Run | SQLite matched every row, also for a delete. Fixed in the provider, `a_name_without_a_column_is_never_a_text` |
| `hidden` and `private` fields in JSON, errors, joins, pages and conditions | Run | Not shown. ⚠️ By name, `where(code: "x")` still asks another file's `private` field, as in RECORDS-1 |
| The compiler difference, editor and help included | Read only | Nothing found |

### DATABASES-1 · Open transactions and commands that run in a project · Reviewed

24 December · Compiler maintainers · `feat/databases`. Files: `src/service.rs` (`held`, `done`), `src/modules/blocks.rs`, `src/program_command.rs`, `src/project_command.rs` (`program`), `src/system.rs` (`attended`). In kscript-libraries: `services/src/storage/` (`open.rs`, `migrations.rs`, `adopt.rs`).

| Change to review | Rule it must keep |
| --- | --- |
| The host marks `sql.begin` and sends `done` | No request begins inside the transaction of another one, also after a timeout, a throw or a fatal limit |
| `projectBlocks("..")` | Fixed when the program is compiled, from the project's own modules. It gives a library no file access |
| A library command runs as a program | No grant without a flag on the command line, the same lock as the main program, refused in production, and the main program's own statements never run |
| The files that a command returns | New `.kscript` files directly in a folder that the library declares. No path out of it, no link, nothing replaced |
| One call of a command may take 15 minutes | Only in such a command. A request keeps five seconds |
| A SQLite file of another program opens closed | Every operation but `sql.adopt` is refused, and `sql.adopt` writes only after its copy is complete |

Executed on macOS: the tests named in [the progress file](progress/2026-12-24-databases.md), with programs killed inside a transaction and inside a migration.

Independent review, 24 December, on macOS. The problems were all in the libraries. [The progress file](progress/2026-12-24-databases.md#security-review) lists each with its test.

| Checked | How | Result |
| --- | --- | --- |
| A throw, a time limit, a killed connection, two at once, nesting, a migration inside `atomic` | Run | Nothing half saved. Totals held |
| Migrations edited, out of order, stopped, six at once, undone twice at once, in production | Run | Two undone at once went too far. Fixed |
| Drops, rebuilds, renames, foreign keys, cycles, existing rows that break a key | Run | Three ways to lose data on SQLite. Fixed |
| `held` and `done` beside the byte frames of main | Run | `cargo test --features host --bin kscript service::` |
| A library command: paths out of its folder, links as file, folder and parent, existing files, two names that differ in case, names of built-in commands, rights without a flag, a changed library, production | Run | Each refused, and nothing was written |
| `projectBlocks` beyond its own tests, Windows and Linux paths | Read only | Nothing found |

### LOCKS-1 · Second program and failed add · Reviewed, other platforms owed

24 December · Compiler maintainers · `fix/everyday-bugs`. Files: `src/modules.rs` (`lock_covers`, `rights`), `src/commands.rs` (`Made`), `src/main.rs` (`managed_site`).

| Change to review | Rule it must keep |
| --- | --- |
| Without `--locked`, another file in the folder runs on the main program's lock | Same package bytes, versions, paths, imports and grants as the lock. An unlisted package is refused and the lock is never written |
| A failed `kscript lib add` deletes what it copied | Only paths that command created. A folder that is not empty stays |

Reproduce with `cargo test --locked --features host,ide,fast-build --test it -- packages:: package_authority:: commands::`. Linux and Windows are untested.

Independent review, 24 December, on macOS. No way past the lock was found.

| Checked | How | Result |
| --- | --- | --- |
| Changed bytes, version, manifest, path or import. Grants added, removed or swapped. Links, renamed files, edited locks, `--locked`, dev locks, standalone builds | Run | Refused, or covered where the rules say so. A second program never wrote the lock |
| Failed adds with existing folders, links in their place and read-only folders | Run | Nothing of the user's was removed or followed |
| 60 adds stopped with Ctrl+C | Run | The next add worked. Some left a hidden `libraries/.add-PID` folder, as before this change. Open |
| A project that lost two library folders | Run | Each add removed its own copy again. Fixed: `commands::lost_library_folders_come_back_one_add_at_a_time` |
| Advice for a dev lock | Run | It named the command for the other lock. Fixed: `packages::the_advice_for_a_lock_rewrites_that_lock` |
| `managed_site`, `src/agents.rs`, `src/debug.rs` | Read only | Agents still require an exact lock |

### PLAN-1 · Record construction and projection · Open

19 December · Compiler and library maintainers · base `9faf20f`. The [language plan](plans/plan-language.md) owns proposed semantics. On the development CLI save each case separately as `main.kscript` and run `kscript main.kscript`.

```text
interface Price { rate: float = 1.5 }
interface Item with [Price] { name: string }
echo Item(name: "a").rate
```

`Price().rate` gives `1.5`. The composed call gave `KS_MISSING`. **Closed** (19 December, step 02): both give `1.5`, checked by `cargo test --locked --test records composed`.

```text
interface User { name: string, active?: bool }
let u: User = {name: "Ann", actve: false}
echo u->toJson()
```

The extra key disappeared under the projection rule of the time. Before changing source literals, protect deliberate projection of already typed values in `tests/declared_fields.rs`. Check catalogue consumers for intentional extra fields. **Closed** (19 December, step 02): the literal is `KS_FIELD` with `fix: active`, typed values and JSON still project (`cargo test --locked --test records --test declared_fields`).

## 19 December · record defaults and strict literals, security review (plan step 02)
Independent review, static plus executed on macOS. No sealed or hidden bypass, wrong-module default, grant change, projection weakening or panic. One low finding, fixed with `tests/records.rs` `large_nested`: the literal check was fields × keys at every nesting level (43.9 s debug, now about 1 s). Accepted: `Unknown field` echoes a source key of up to 64 bytes, as other name diagnostics do. Not probed: a package with grants, LSP latency, Linux and Windows.

## 18 December · shared state security review (kscript-libraries `feat/shared-state`)
Independent review, static plus executed. No critical or high findings. Fixed with tests in `services/src/shared.rs`: a large write could evict rows past the request deadline and never finish (medium), and `lock` could overrun its wait by the busy timeout (low). Documented in the provider README: wall-clock expiry, evictable values and unfenced `put`, full limit tables, unsalted key digests. Not run on Linux or Windows. No handoff.

## Open findings

| Finding | Evidence | Next check |
| --- | --- | --- |
| A library `Self.Field` result is typed as the caller's field enum but the library checks it only as `string` (19 December) | Read only | Probe with a library verb returning an unlisted name, then check it at the caller as `Self` results are |
| A `fn` bound with `let` and called by name is inlined, so it reads later values of an outer `var` and can assign it, though [language](docs/language.md) says captures are copies and assigning one is `KS_IMMUTABLE` (main 48248ad, 18 December) | `var h = 1` / `let f = fn() { h = 2` newline `return 0 }` / `f()` / `echo h` prints 2 | Reject or copy captures in the inlined form; unowned |
| A child that exits without reading stdin makes [`collect`](src/process.rs) report `KS_IO` | Read only | Decide whether `EPIPE` on stdin is a failure, then add a `tests/process.rs` case |
| The [editor launcher](src/commands.rs) excludes only the exact working directory from its PATH search | Read only | Exclude every directory under the project root |
| [`copy`](src/host.rs) accepts a source below a linked directory (`alias/nested`) that the grant root check refuses | Executed on the VM and natively | Decide whether copy walks ancestors like `root()`. Tests need canonical roots on macOS |
| The LSP [rebuild](src/lsp/workspace.rs) re-parses every module on each change | Read only | Measure with a 50-module project before caching trees |
| A case-variant `bootstrap` listing loads one file twice on a case-insensitive file system, as imports do | Static | Normalise case on those file systems |
| The persistent listener needs a fresh per-request budget after a disconnected client | Static | Exercise with `tests/web.py` |
| Windows link counts and Linux/Windows CI for the grant and editor reviews | Not run | Verify on CI |

**18 December · static files (owner: gap-static, `feat/static-files`).** Independent review (static plus executed, macOS): fixed with tests the slow-reader stall (30 s ceiling), rewrite during a send, request budget growth, stale non-Unix hash, `--public`/`--write` overlap, oversize files and the Linux close. Open, accepted: hard links are not refused on Windows, a case-insensitive file system serves capitalised names, a FIFO swapped in mid-request can block (trusted tree). `service::tests::timeout_discards_channel_without_replay`, `block_editor::scoped_navigation_resolves_only_eligible_exports`, `profiles` and `test_pr_profile` fail identically on main `ccb9d32` (macOS).

**18 December · HTTP headers, cookies, redirects · security review.** Branches `feat/http-headers-pin` and kscript-libraries `feat/http-headers-cookies`. An independent review found no critical, high or medium findings. `tests/http_policy.py` (VM and standalone), the `http_policy` tests, adapter pins and cookie type probes were executed. Windows and the full Rust suite were not. Owner: Outcoded gap coordinator.

| Open finding | Severity | Next check |
| --- | --- | --- |
| Response cookies allow 8 x 3800 bytes but a request header line over 8192 gets 431, so a handler can lock a browser out | Low | Cap total `Set-Cookie` below the request limit |
| A routed dependency without `listen` can return cookies with any host-only name except `__Host-kscript*` | Low | Decide whether cookie names need declaring, or document it |
| A declared CSP replaces the default, dropping `form-action` and `base-uri` | Low | Document it or use a fuller example |
| A root app with `httpPolicy` and no lock can add `redirectOrigins` with no review | Low | Require a lock when a policy is present, or qualify the docs |
| Docs still say generic server failures although `expose: true` exists | Info | Fix the sentence in docs/security.md |
| The cookie cache guard is a substring test | Info | Parse the directives |
| Host-only and domain cookies may share a name; a public `Cache-Control` can be selected on an authenticated page | Info | Document |

**18 December · first-batch security review (clock/env grants, listen by name, HMAC).** Branches `feat/clock-env-grants`, `feat/listen-by-name`, kscript-libraries `feat/crypto-hmac`. An independent review found no critical, high or medium findings. Owner: Outcoded gap coordinator.

| Open finding | Severity | Next check |
| --- | --- | --- |
| Standalone binaries print no plain-HTTP warning for `--listen-public` | Low | Warn from the built program and test it |
| `--listen-public NAME:PORT` lets DNS choose which local interface is bound | Low | Decide whether to require an address or document the trust in the resolver |
| A manifest allows 16 `env:` names per dependency but a run allows 16 `--read-env` in total | Low | Align the limits or name the total in the diagnostic |
| `hmacSha256` accepts a 1-byte key | Low | Decide on a minimum key length |
| The crypto README overstates `CryptoService` for oversize input | Info | Check the actual code raised and fix the README |
| The `kscript serve` help line for `--listen-public` usage still leads with `IPV4:PORT` | Info | Show all three forms |
| The HMAC key is not zeroized | Info | Consider `zeroize` |

**17 December · F21 value rules (owner: F21 session, `feat/value-rules-0e3f92`).** Touches `refinement()` in `src/syntax.rs`, the typed block property parse (`Username(unique)` flags ride in `Child.modifiers`), `field_type` in `src/compiler/scoped.rs`, `Rule.fold` in `src/refinement.rs`, the image format (one more `u32` per rule: image bytes change) and `src/editor.rs` rule completion. F20 should avoid those. Open: rule data for `CHECK` needs about 1,920 bytes and is 808 over the 2,100,000 budget; a decision is with the parent. Size now 2,098,888. Owner: F21 session.

**17 December · F19 docs and attributes (owner: F19 session, `feat/doc-attributes-e53357`).** For F18: `crate::doc::describe(graph)` and `metadata_of` give per-symbol `docs`, `examples[{title, code}]`, `deprecated{use}`, `see`, `category`, `experimental`, `internal`, `throws`, `parameters[{name, docs}]`, `members`. It is compiled for `lsp` and `testing`. F18's `comment()` can call it instead of `lsp::doc_comment`. For F17: only `src/syntax.rs` (parser) changed in production code, not `src/compiler/*`. Size +2,400 bytes. Open: block-child and shared-name deprecation use sites. Run `cargo test --all-features --test doc_attributes`. Independent review (17 December, static + executed): fixed with regressions in `src/doc.rs` tests and `tests/doc_attributes.rs`: quadratic hover in the LSP (docs now indexed once per document, exact-start lookup, so locals no longer inherit docs), `doc` slicing a contract part with the entry's text (now `Module::own_statements`), a non-parsing example file passing silently, uncapped parameter docs. Open, documented: `kscript test DIR` runs `@example` in any `.kscript` under DIR, including vendored packages, with the authority of a sibling `.test.kscript` (no extra grants, same lock and pin checks); `@name` inside a function body is the older handle expression and is not checked; attributes past the 150,000-token budget are not read.

**17 December · catalogue decoupling · security review.** Branch `feat/catalogue-decoupling-c63f16`, kscript-libraries `feat/catalogue-release-by-tag` and `feat/libraries-on-lang-main`. An independent review (executed unit tests, a 60,004-case Rust/Python range fuzz and an `option_env!` probe; the rest static) found nothing high. Fixed with regressions: an empty `KSCRIPT_CATALOGUE_PUBLIC_KEY` now means no key, and release checks the variable's form. A non-ASCII key no longer panics (`catalogue::tests`). Setup drops an index the staged CLI did not verify. `dist.py` refuses the fixture catalogue. The Python range port now matches the compiler on i64 overflow, `\x1c`-`\x1f` and UTF-8 length (`tests/compiler_range_cases.txt`). Owner: catalogue decoupling session until merged, then release owner.

| Open finding | Evidence | Next check |
| --- | --- | --- |
| A release CLI accepts a `prerelease`-signed index | Static | Pin the accepted channel at build time |
| Setup takes its rollback limit from the installed index, also when the publisher did not sign it. A leaked key that signed a very high tag blocks every update until KScript is uninstalled | Executed, 24 December | Decide whether an update may ignore the tag of an index that it has just refused |
| A PR that lowers `catalogue.json` passes CI. Only release and the raise bot refuse it | Static | Run `tools/catalogue.py check --not-older-than` against the base branch's file in the quick job |
| Sibling index and signature reads check metadata, then read (TOCTOU, unbounded read by a local writer). The signature still protects integrity | Static | Open without following links and read with a size cap |
| A new test file using `needs_released_catalogue!()` could miss the `KSCRIPT_REQUIRE_RELEASED_CATALOGUE` run and skip silently | Static | Have `check.py` compare macro users with the CI test lists |
| The raise bot's PR uses `GITHUB_TOKEN`, so CI does not start on it | Static | Use an App token or review manually |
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

**17 December · F12 route index (open, decision pending).** F12 recommends a program-wide index built by a link pass from `->name(x)` with literal paths, read by the LSP from the same graph. It adds one routes hook, `modifyName(self, name: RouteName)`, beside F3/F4/F9's `handleText`, `param`, `reject` and `fail`, and shares `KS_ROUTE_PARAM` with F4. Routes-block sessions (F3, F4, F9): keep `->name` free as a modifier. Owner: F12 session (`feat/f12-named-routes-163097`).

**17 December · F3 `handleText`.** Independent review: no type bypass. Fixed from it: refined and native text now count as text, and return order no longer picks the hook. Open: hover and completion do not show the bound hook, `notebook` is not yet ported (needs F4), and Windows and Linux are unchecked. Routes needs this compiler: a routes 0.3.0-rc.1 `lib add` on an older compiler fails on string handlers. Handoff: libraries PR first, then this one.

**17 December · F6 · catchable typed boundary · compiler and libraries.** Branch `feat/f6-typed-input`. Adds `Op::Boundary` as image opcode 48 in [image_codec](src/image_codec.rs). ⚠️ F4 (`feat/f4-param-hook`) also takes 48 for `Parse`: whichever merges second renumbers to 49. `runtime::boundary` and `refinement::locate` are reusable for F4 record parameters. `Rule` gains `name` (serialised in images and native source). `catch … => return value` parses as `E::Unary("return", …)` and compiles only as a binding's handler. Size: the CLI embeds runtime source text for native builds, so comments in `runtime.rs` and `refinement.rs` cost bytes. [build.rs](build.rs) now packs those six sources like `values.rs` (byte-identical output). Static musl CLI: main 1,989,448, branch 1,983,112. Independent review (executed on VM, native and image): no fatal code becomes catchable and no input text reaches `err`. Fixed from review: `locate` re-validated per level (about 15× cost per failing request), now one pass. A map literal's field refinements were fatal inside the catch, now one boundary. Accepted: `KS_OVERFLOW` from input conversion is catchable at the boundary. A crafted image with an out-of-range `Boundary` operand panics, like `Cast`/`Refine`. Open: text-to-int for form fields (decide with F4), whether input binding drops extra fields. Owner: F6 session until merged.

**17 December · F8 · query `Self` forms · prototyped (C + D + G), E next.** Owner: F8 session, branch `feat/f8-on-f7` (merged with main after F7 #18). A `self` export may use `values: Self`, `column: Self.Field` and `Self`/`Self?`/`Self[]` results, bound to the model that started the chain (`Book->where(owner: o)->sortBy(.id)`). Files: `src/compiler/queries.rs`, `bind_call` and `expr` in `src/compiler.rs`. Run `cargo test --locked --test queries`. Open: E (dot predicates `.owner == user`) needs a grammar change, a closed predicate lowering and a security review. Imported `models.Book()` factories are not tagged yet. The production CLI budget is now 2,100,000 bytes. Owner: F8 session.

**17 December · F5 lazy guards review.** Independent review executed guard denial, throws, unmatched routes, ordering, grants, lock drift, step and recursion limits on the VM, image and native build. It found a group parameter named `use` or `failure` silently taking the guard (handler ran unguarded) and stacked duplicate `use:` labels. Both now fail with `KS_SIGNATURE` and `KS_DUPLICATE` in [lazy guards](tests/lazy_guards.rs). Open: the library still decides whether a rejection blocks the handler (unchanged trust). A library that forwards a `function` parameter as a guard fails closed with `KS_GRANT`. ⚠️ `kscript run … --locked --read x` ignores `--read` because `--locked` must be last (fails closed, easy to misread as a grant bug). The F9 `fail` region wraps only the handler, so a guard that throws is not caught by `fail` (fails closed, uncaught). Owner: compiler (F5).

**17 December · F10 · migration blocks (libraries `02ae8ae`, repin pending).** Adds `kscript/migration` and `sql.dialect()` in `kscript/sql` 0.1.0-rc.3. The SQLite service now allows `printf`, because ADD COLUMN calls it. Finding: nested blocks (`create("t") { … }` inside a block) need a `leaveCreate`-style hook and a group child needs `()` before the brace. A map field named `length` reads the map size, so use another name. The block name `sql v1 { … }` idea was dropped for this design. Open: PostgreSQL suite runs in libraries CI only. Owner: libraries.

**17 December · F7 · block-declared types · contract for F8.** Owner: F7 session, `feat/f7-block-types-5e8c87`. A library opts in with `field(self: S, name: string, type: FieldType): S` and exports `interface FieldType { name: string, nullable: bool, refinement: string?, default: any }`. A top-level `alias Book(...) { id: int, title: Title?, days: int = 0 }` with a capitalised name then declares `interface Book` and `enum Book.Field` in its module (exported with `export alias Book`). Spellings: `Book`, `Book.Field`, `models.Book`, `models.Book.Field`, the value `Book.Field.title` (local only) and bare `title` where `Book.Field` is expected. Files: `src/modules.rs` (`block_types`), `src/compiler/scoped.rs` (`field_type`), `src/compiler.rs` (dotted local types). F8 can rely on `M.Field` as an ordinary enum type. A function or route handler can read a script-level `Book`: a non-exported block also lowers to a private zero-argument factory `fn Book()`, called where `Book` is unbound (`model_factory` in `src/compiler.rs`). No dependency on phase B: the lowering touches no `handle`, `param` or `fail` code. Run `cargo test --locked --test typed_blocks --test contracts`.

**17 December · F13 destinations (open, owner: F13 session).** Catalogue pin `de13ac7` (kscript-libraries `feat/f13-deploy-destination`, merged with `3b8812b`) supersedes `3b8812b`. It bumps docker to 0.3.0 and fly, kubernetes, server and systemd to 0.2.0. Libraries CI pins compiler `730c3dd`, so `tests/destinations.py` is not wired into it until that pin includes F13. The production CLI grows by 3,008 bytes (local musl build). `link_builders` in `src/modules.rs` now also lowers `to:` destinations. Check for overlap before editing it. An independent review (executed and static) found nothing blocking. Lower findings are in the F13 chapter. Linux, standalone and editor parity remain unchecked.

**17 December · F9 hook contract.** `fail(self: S, err: map): R` binds when the selection is first built in [`block_child`](src/compiler/scoped.rs), with `R` equal to `handle`'s result. The guard wraps `handler_reference` and `handler_body`, so F3 `handleText` and F4 `param` conversions run inside it. F4 must call `reject` before a conversion can throw, or the failure answers 500 through `fail`. `fail` is reserved in `scope_child`. An independent review executed fatal codes (`KS_DIV_ZERO`, `KS_STEP_LIMIT`, `KS_VALUE_LIMIT`, cast `KS_TYPE`, `KS_ASSERT`, `KS_GRANT`), guard balance, nested blocks and `fail` throwing, on the VM and standalone. It found nothing blocking. Open: a library `context` hook failure lands in `fail` (500 in routes), `KS_TIMEOUT` was only checked statically, and only macOS was tested. Owner: F9, with F3 and F4 to confirm.

**17 December · catalogue pin `8568536`.** Libraries #2 and #3 bumped 30 package versions, including `kscript/run` 0.4.0 and `kscript/lsp` 0.3.1. Rebuild local catalogues at that ref. Older ones fail `lib add` and the lsp version checks. Open: Windows and Linux were checked by CI only.

**17 December · named builder steps review.** An independent review of [`link_builders`](src/modules.rs) reproduced a stack overflow. About 700 listed steps aborted `kscript run --plan` and `kscript check`, because the lowering skipped the parser's 48-link chain limit. It now reports `KS_SYNTAX`. The [builder tests](src/compiler/builders.rs) cover 48 and 49 steps. The review executed checks showing that the lowering adds no target, call, capture or lock change beyond hand-written `fn build`. Open items: lowering diagnostics carry no `file` key, the LSP drops its workspace graph on a malformed step, and the release-build, standalone and non-macOS paths are unchecked. Owner: F1 in elegant blocks.

**17 December · F11 query SQL on hover.** Decision A (library templates, `export const <verb>Sql: string = 'WHERE {match}'`) is prototyped in the [LSP](src/lsp/sql.rs). ⚠️ Under `lsp` only, the compiler now records `->verb` calls resolved to an imported `self` export, so hover and definition reach them. F8 owner: `{match}` reads named arguments that are not declared parameters, so `...match: Self` needs no change here. `.field` shorthand already prints as a word. Open: `kscript/orm` templates after F8, table from the F7 model. Owner: F11.

**17 December · F22 handler injection (handoff).** Compiler branch `feat/handler-injection-ecec14`, libraries branch `feat/handler-injection`. Merge compiler first, then raise the catalogue tag. Open: `view Name(params) {}` (needs live-components `component`), `Page<T>` (needs F20), the `policy` fixture (needs the policy-block library work). Overlaps: `src/compiler/scoped.rs` (`lead` parameter threaded through guard and ability lookups), `tests/handler_params.rs`. Security review findings go in the notes folder file `handlers-security-review.md` until covered by a regression.

F22 security review (static + executed, notes folder `handlers-security-review.md`): fixed a local body interface shadowing a provider's type name (now `KS_TYPE`), undeclared form fields (now dropped), `-07`/`-0` integer text (now rejected), `auth.guest` treating a bad token as anonymous. Open info: an uncaught `Type` failure in handler code answers 422 (filtered path and type) rather than 500.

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

## 17 December · docs translation step (`tools/docs_translate.py`), independent review done
Findings S1–S13 fixed with a regression each in `tools/test_docs_translate.py` (S1 unterminated tag injection, S2 redirect, S3 key in traceback, S4 nesting, S5 text quotes, S6 length, S7 worst-case cap, S9 state, S10 symlink, S11 dry-run writes, S12 literal placeholders, S13 deadline, S14 uploaded files deleted). Open: S8 (state is per-run, so a piece the model always fails is paid twice again each release; the denylist belongs in the release hook). Original scope: secret handling (`OPENAI_API_KEY`), content sent (docs text only), prompt injection from docs text, validation of model output, atomic writes, spend controls. Findings go here before merge.

## 17 December · named environment values in command plans (security review)
Independent review of `src/command_env.rs` and `execute`. Static plus a scratch crate running `expand`; the full `kscript deploy --exec` path is covered by `tests/commands.rs::named_values_*`.

| Finding | Severity | Resolution |
| --- | --- | --- |
| F1 a granted name can be sent anywhere the executable reaches | Medium, design | Plan must declare names in `values` (`declares`), `--plan` shows `passEnv`, docs say use a dedicated variable. Residual: the grant is per name, not per position |
| F2 no list of needed names | Medium | `passEnv` in the plan output |
| F3 a `file` secret survives a kill (`panic = "abort"`, signals) | Medium | Next run sweeps our `kscript-<pid>-<hex>` folders older than 20 minutes. Residual: up to 20 minutes on disk after a kill |
| F4 unbounded expansion | Low | 1 MiB cap, unit test |
| F5 values in argv visible via `ps` | Low | Documented: secrets go in `file` or `input` |
| F6 file written before later checks | Low | Open, removed by Drop. Final newline documented |
| F7 no literal marker | Low | Documented |
| F8 `required` and marker overlap | Info | Refused with `KS_GRANT` |

## 17 December · docs translate job + pieces (`.github/workflows/docs.yml`, `tools/docs_pieces.py`), independent review done
F1 (High) artifact name poisoning from a PR run: fixed, the seed comes only from an unexpired artifact of a tag push in this repository. F2 (High) `apply` inserted stored translations unchecked: fixed, each value must keep the source's tags and code and add none, else English and counted missing. F4 batch id from state validated, F6 unzip uses fullmatch, never overwrites, F8 symlinks kept as links. F3 open (needs the owner): `OPENAI_API_KEY` is an org secret, so a collaborator with write access could add a workflow on a branch that reads it. Move it to an Environment limited to `v*` tags with required reviewers. F5 and F7 are availability only.

### STEP10-1 · Real browsers cannot sign in with `kscript/auth` · Closed

22 December · Library maintainers · kscript-libraries `ec2ff47`. `kscript/http` sends `Referrer-Policy: no-referrer`, so Chromium posts a form with `Origin: null`, and every `auth.browser*` POST answers 403. The HTTP tests write the `Origin` header themselves and pass. Reproduce with `python3 -B tests/issues_web.py CLI SERVICES --browser` after removing `formPage` from `examples/issues-web/main.kscript`.

Fixed in the issue tracker only: pages with a form declare and send `Referrer-Policy: same-origin`. No check is weaker. Remaining: `examples/browser-auth` and any application that follows the `kscript/auth` guide, then a browser case for each. Next owner: library maintainers.

23 December · fixed by [kscript-libraries #127](https://github.com/orimovo/kscript-libraries/pull/127), in `catalog/473.1`: `kscript/auth` exports a `same-origin` `referrerPolicy` for pages with a form. The library CI runs `tests/browser_auth.py` without `--browser`, so the Chromium case does not run there.

### STEP10-2 · Optional client and issues starter, security review · Closed, one question

22 December · Independent reviewer (Opus) · fixed before the first push. Static review plus Chromium probes and mutation of the client.

| Finding | Fix and test |
| --- | --- |
| A save whose fresh read failed looked refused | The examples answer 503. `component_client.py`, `issues_web.py` |
| A refusal that redirected looked saved | The client refuses redirects. `component_client.js` |
| A draft moved to another row's form | Rows that cannot be told apart are replaced. `component_client.js` |
| The starter did not show the `http` entries and delegations it writes | Listed in the result. `tests/issues_starter.rs` |
| A catalogue could supply a lock or two names for one file | `KS_CATALOG`. `tests/issues_starter.rs` |

Open question for library maintainers: `page->refresh` keeps a 403 from the read after a successful write, and `component-lifecycle.test.kscript` asserts it. Should that be 503 for every application?

### HIDDEN-1 · hidden values · open (documented limit)
18 December, `feat/hidden-fields`.
`src/refinement.rs` `Rule::kind`: converting a record with an already hidden field to a refined field type (`oneOf`, `min`, `pattern`) validates the content, so success or a `Type` failure answers a question about it without `->reveal()`.
Kept because re-checking a record must revalidate its hidden fields, and writing the type is as deliberate as `reveal` ([limits](docs/language.md#hidden-fields)). Next owner: the user, if `hidden` should ever bind script authors.

### CI-REDIS-1 · Redis "nothing but reads is sent" test failed once · Closed: a stopped helper may connect and send nothing, fixed in the test by #253

22 December · step 12 · base `f2bdd0a`, [CI run 51180712941](https://github.com/orimovo/kscript-lang/actions/runs/51180712941), `frontend (ubuntu-24.04, 2)`. `tests/parallel_reads.rs:365` in `redis_reads_agree_on_every_backend_and_need_the_same_grant`: a connection the fake recorded did not contain `PING`, on the VM. The message does not print what was recorded. 150 local macOS arm64 runs passed.
Unverified guess: a helper connects and the block fails before it writes, which records an empty string. Next: print `sent` in the assertion. Do not relax it until that confirms no non-read was sent. Next owner: step 11.

### CLI-1 · `--locked` is read by position · Open

21 December · step 23 owner · base `913fb32`. Files: `src/main.rs` (`extra.last()`, `options.last()`), `src/project_command.rs`. `kscript serve main.kscript --port 0 --locked --workers 2` fails `KS_GRANT` while `--workers 2 --locked` works, because `--locked` is only recognised as the last argument. The error does not say so. Help now says "give it last". Needs a decision: accept it anywhere (touches every reader of the flag, security-sensitive), or reject a misplaced `--locked` with a usage error. Next owner: CLI maintainer.

### LSP-BOOTSTRAP-01 · Editor workspace · Open
21 December 2026, unowned. Seen on `f94ae23` and on the step 17 editor branch, identical on both.
In a `kscript make app DIR --fullstack` project with both locks, `kscript lsp --workspace DIR` reports `KS_IMPORT` on opening `main.kscript` ("Import a block library directly") and `routes/web.kscript` ("Imports are disabled for isolated sources"). `bootstrap` route files are not indexed, so rename is refused there.
Next: index `bootstrap` route files in `src/lsp/workspace.rs` and add an LSP regression.

### STEP15-U · Unions of structs, security review · Open

22 December · Compiler maintainers · `feat/struct-unions`. An independent reviewer executed probes on the VM and standalone executable. No private or hidden value was readable, and no arm ran with a value that breaks its struct's types or rules.

| Finding | State |
| --- | --- |
| A member with a function-typed field panicked the compiler | Fixed: `a_member_may_have_a_function_field` |
| Long struct chains overflowed the stack, and many casts compiled slowly | Fixed, one cached walk: `a_union_costs_no_depth_and_long_type_chains_compile`. No timing test |
| A value kept its old member mark after a check as another struct | Fixed in two steps, the second for structs with `private` or `private set` fields (re-check at `ad2ced2`): `a_value_checked_as_another_struct_is_no_longer_the_member`, `a_union_neither_loses_nor_forges_a_private_field` |
| A union used two depth levels, then one at the root | Fixed, tested at 48 and 49 levels beside a plain struct, same test as the chain |
| Merge with step 18d: a union in `call.key` or `slot` was refused at run time (`KS_HIDDEN`), also a struct just matched out of one | Fixed, the encoding names the member: `a_kept_result_tells_equal_looking_structs_apart` |
| `holds_union` walks once per distinct cast target, so many distinct casts are quadratic: 3,000 took 1.33 s (reviewer's figure) | Open, low. Only in programs with a union |
| Callbacks, generic results and untyped functions are checked at run time, not by the compiler | Documented, fails closed |
| `Box<Pet>` from `Box(item: Dog(..))` is `KS_TYPE` | Open, fails closed |

Not reviewed: language server, formatter, released libraries, Windows and Linux.

### STEP19-2 · Model IDs and relations, security review · Open

21 December · Compiler maintainers · PR #210. An independent reviewer executed probes against `src/compiler/exposure.rs` and `src/compiler/relations.rs`. An unexposed model's fields reached a response only when an exposed model composed it (now refused) or declared the same fields itself (documented).

| Finding | State |
| --- | --- |
| A self relation linked by the model's own ID | Fixed: `a_model_related_to_itself_needs_a_second_id_field` |
| A `User.Id` in a written `list<Post.Id>` | Fixed: `a_model_gets_its_own_id_type` |
| Slow projection of many exposed models that hold each other | Fixed, no timing test. 45 dense models checked and ran in 1.2 s, debug build |
| ⚠️ `a ?? b`, a ternary, `if` as a value, `push`, `list[0]` and a whole record passed as another lose the ID's model | Open, listed in [the language chapter](docs/language.md) |
| `orm Admin(exposed) with [Secret]` sent the fields of `Secret` | Fixed, refused: `an_exposed_model_composes_only_exposed_ones` |
| ⚠️ An exposed model or struct that declares the same fields passes an unexposed value through | Documented in [security](docs/security.md#exposed-models) |
| Re-review: a model's own ID was refused in its own written list | Fixed: `a_model_gets_its_own_id_type` |
| Re-review: `parent: Cat.Id` written before `id: orm.Id` linked by `id` | Fixed: `a_model_related_to_itself_needs_a_second_id_field` |
| `interface Card with [Secret]`, where `Secret` is a model, reports a false `KS_FIELD` | Open, not compared with the parent revision |
| A projected value adds the 48 level nesting limit | Open, fails closed |

Not reviewed: hidden record types, private fields across files, tagged enums in standalone builds.

### STEP18-CD · Add-on arguments, `call.key` and `slot`, security review · Closed, limits documented

22 December · Compiler maintainers. An independent reviewer executed probes on the VM and native builds against `src/compiler/add_ons.rs` and `src/slots.rs`. No crossing of packages, users or tenants, no gained grant and no recoverable hidden value was found.

| Finding | State |
| --- | --- |
| A `->can` on a route inside a kept function was skipped by a kept value | Fixed, refused, `->use` too: `a_kept_function_cannot_hold_a_guarded_route` |
| `->say(shared)` meant `true` beside `let shared = false` | Fixed, refused: `a_flag_that_shares_a_name_with_anything_is_refused` |
| Results typed as a list of a declared type were stored and never found | Fixed: `a_kept_list_of_a_declared_type_is_answered_from_the_slot` |
| A sealed value returned as `any` is kept, and comes back as `any` | Documented in [security](docs/security.md#kept-results) |
| Hashing 3 MB of arguments takes about 8 ms, outside the step budget | Documented. The request deadline still holds |
| A short argument can be guessed from `call.key` | Documented |

Not covered: dev reload, exported calls and the test runner as executed checks, concurrent load on one slot, Linux and Windows.

### STEP18-E · Add-on listings and sealed results, security review · Closed, one older gap

22 December · Compiler maintainers. An independent reviewer executed probes against `src/compiler/add_ons.rs`, `src/editor.rs` and `src/lsp/workspace.rs`. No way past the slot refusal, no leaked default and no panic was found.

| Finding | State |
| --- | --- |
| `describe` walked the result's types once per function and add-on: 25 s for 48 KB | Fixed, kept per type: 0.6 s in a debug build. No regression test |
| A file without imports was never offered its own add-ons | Fixed: `completion_offers_only_the_add_ons_that_fit` |
| The editor offered a package an add-on it lacks the grants for | Fixed: `a_package_is_offered_only_add_ons_it_has_the_grants_for` |
| `describe FILE` gave offsets into a `parts` file without naming it | Fixed, `file` names it. No regression test |
| An error in a `parts` file's add-on is shown on the index file | Open, older. The build still fails |

Not covered: MCP, Linux and Windows outside CI, release-build timings.

### STEP19-3 · `by:` and many to many, security review · Open

22 December · Compiler maintainers · PR #219 and kscript-libraries#109. An independent reviewer executed probes on the VM and standalone with SQLite. No SQL injection, exposure bypass or panic found.

| Finding | State |
| --- | --- |
| Two models of one name shared a hidden link table and read each other's rows | Fixed, refused across the program: `a_hidden_table_belongs_to_one_pair_of_models` |
| A link model on one side only, so the sides read different tables | Fixed, refused: same test |
| `key:` naming a field other than the `Id` linked the wrong rows, also for `HasMany` | Fixed: the compiler sends `key` and `toKey`, `kscript/orm` throws `ModelError`. `a_relation_says_which_fields_its_ids_come_from` and `storage-many` |
| Re-review: a hidden relation beside a two-sided link model was refused | Fixed: same test |
| Re-review: a link model whose `table:` equals the hidden table's name | Fixed, refused by the compiler for every model: `a_hidden_link_table_is_not_a_models_table` |
| Two sides that name different link models are accepted | Open, both are written out |
| A table name over 63 characters fails only when run | Open, fails closed |
| `post: hidden Post.Id` is not seen as a linking field, and the message does not say so | Open, refused |

Not reviewed: PostgreSQL, Linux and Windows, concurrent `link` calls, the real web library.

### STEP19-4 · Link tables, typed rows and `Post.Id | Video.Id`, security review · Open

22 December · Compiler maintainers · PRs #246 and #247, with the `kscript/orm` branches `feat/orm-where` and `feat/orm-targets`. An independent reviewer executed probes on the VM and standalone with SQLite. No SQL injection, exposure bypass or panic found.

| Finding | State |
| --- | --- |
| `HTTPLog.Id \| HttpLog.Id` shared the stored name `http_log`, so one model's relation read the other's rows | Fixed, refused: `only_ids_of_models_of_one_library_are_joined`. `kscript/orm` refuses a repeated model too: `storage-targets` |
| A constant or variable `type` in a literal skipped the ID check | Fixed: a constant is read, anything else is `KS_CONST`: `the_id_of_another_model_is_refused` |
| A `catch` after a literal compiled it without its type, so `{type: "post", id: videoId} catch Type` and a plain `post: Post.Id` field skipped the ID check. Also with another error name, and in an argument, a return or an assignment | Fixed, refused: `a_catch_does_not_hide_whose_id_a_literal_holds` |
| `create` and `update` of `kscript/orm` take an untyped `map`, so another model's ID is accepted | Open, [documented](docs/blocks.md#model-ids-and-relations) |
| `on: Note.on?` and `list<Note.on>` gave a nullable or listed field | Fixed, refused: `only_ids_of_models_of_one_library_are_joined` |
| A `where` on a relation's other model, built by hand, was ignored | Fixed in `kscript/orm`, refused: `storage-targets` |
| Checking many models with 32-part fields grows faster than their number: 21.7 s for 800, debug build | Open |

Not reviewed: PostgreSQL, Linux and Windows, release builds of the CLI, the real web library, MCP and `describe` output.

## 23 December · deploy plans with steps, `kscript/server` 0.3.0 and the site's deploy job (independent review done)

Paired branches `feat/deploy-provider-powers` (here) and `feat/deploy-container-sites` (kscript-libraries). The reviewer ran the CLI, and the receiver with a fake Docker and some throwaway containers. No critical or high finding. It found no way past `--exec` or `--pass-env` and no Dockerfile, Compose or marker injection.

| Finding | Severity | Resolution |
| --- | --- | --- |
| S1 a key without `--name` could use every version 2 policy | Medium | Refused. Test in `stack.py` |
| S2 a branch can carry its own workflow and ask for the environment's secrets | Medium | **Owner**: [environment limits](site/README.md#package-and-host). Nothing in the repository can stop it |
| S3 the workflow's push token went to the server | Medium | Not sent. The server has a read-only login of its own |
| S4 to S6 recovery lost containers after a crash, stopped at the first error, or used the new settings | Medium | Moves are recorded before they happen, each is tried, a release keeps its settings. Tests in `stack.py` |
| S7 an upload key can swap a folder below its own for a link that Docker later mounts | Medium | Documented: mount the upload folder itself, limit the key with `rrsync -munge`. **Open** as a check |
| S8 a bad `files` entry or a NUL in a later step surfaced after earlier steps ran | Low | Checked first. `tests/deploy_steps.rs` |
| S9 to S11, S14 `--rm` containers, tasks that outlive their time, an unapproved image in the history, credential helpers | Low | Fixed. Tests in `stack.py` for all but the helpers |
| S12 the plan check of `kscript/run` is only a sanity check | Low | Said so in the code. The lock and `--exec` are the limit |
| S13 `rrsync` doubles an absolute path | Low | `Upload(restricted: true)`. Checked with the real `rrsync` 3.5.0 |

### MEMORY-1 · Memory budget and connections, security review · Open

23 December · Compiler maintainers · PRs #267 to #269. An independent reviewer ran probes against a service on macOS.

| Finding | State |
| --- | --- |
| Requests and messages that are not whole yet could delay whole ones when the room for received data is used up | Fixed: `a_whole_request_does_not_wait_for_unfinished_ones`, `a_client_does_not_pay_for_time_the_host_did_not_read`, `a_whole_message_does_not_wait_for_an_unfinished_one`, and `unfinished_bodies_leave_room_for_whole_ones` in `tests/attacks` |
| While messages wait for a worker, a request that needs that memory failed instead of having room | Fixed: `a_request_has_room_while_messages_wait` |
| The totals for connections could pass 1024 descriptors | Fixed, checked when it compiles |
| Without a container limit, socket buffers of other programs in the same cgroup counted against the budget | Fixed: they count only where a limit is set |
| Socket buffer sizes used numbers that some Linux processors give another meaning | Fixed: set only on x86, x86-64, 32 and 64-bit ARM and 64-bit RISC-V |
| Long output with characters of several bytes could end a run or a service that prints JSON | Fixed: `a_cut_keeps_whole_characters`, `a_service_keeps_the_end_of_long_output_for_json` |
| A service waited for whoever reads its output | Fixed: `a_service_goes_on_when_nobody_reads_what_it_prints` |
| A service also waited for a slow reader of its output | Fixed: `a_slow_reader_holds_up_no_request`, `a_service_keeps_no_more_output_than_its_limit` |
| Output that was written still counted as the request's memory | Fixed: `what_a_service_printed_is_not_the_requests_memory`, `workers_that_print_together_keep_their_memory_and_their_lines` |
| A failed script without a terminal wrote its diagnostics into its output | Fixed: `a_failure_is_not_mixed_into_the_output` |
| A managed site wrote its output itself | Fixed: `managed_site_swaps_valid_edits_and_stops_once` |
| A service waited for whoever reads its log on standard error, and a managed site ended when nobody could | Fixed: `a_service_goes_on_when_nobody_reads_its_log`, `managed_site_swaps_valid_edits_and_stops_once` |
| What waits for a worker or for its file was not all counted | Fixed: `whole_requests_count_until_a_worker_has_them`, `a_file_reply_keeps_room_for_its_next_part` |
| Deadlines could give way to work that was ready | Fixed: `what_comes_after_the_deadline_is_too_late`, `a_parked_connection_past_its_time_is_not_let_in`, `a_reply_after_the_deadline_is_not_begun` |
| A pause of the host counted against its clients | Fixed: `a_pause_of_the_host_ends_no_turn` |
| Replies without room and slow storage held up others | Fixed: `a_reply_without_room_leaves_its_worker_soon`, `slow_storage_holds_up_no_other_client` |
| A whole request could wait for a worker without end | Fixed: `a_whole_request_waits_for_a_worker_only_so_long`, `waiting_and_running_are_counted_apart` |
| With one worker, as at the smallest budgets, unread replies held up small requests one after the other | Fixed: `many_unread_replies_cost_a_worker_little` |
| Sockets whose clients read nothing could keep `send` from working for others | Fixed: `a_socket_that_reads_nothing_gives_way_to_one_that_does` |
| Two limits could be passed by one | Fixed: `the_last_place_is_given_once`, `a_head_has_a_strict_limit` |
| Calls that nest without end in a function with many values ended a `--native` program | Fixed: `calls_without_end_are_an_error`, `calls_without_end_fail_only_their_request` |
| A `send` without room could outlast its run, and pass the limit of its socket | Fixed: `a_send_without_room_ends_with_its_run`, `a_socket_has_its_limit_after_a_wait_too` |
| Replies that waited for their file could not end or give way, and could keep their place | Fixed: `a_reply_that_waits_for_storage_gives_way_and_ends_in_time`, `a_reply_whose_file_nobody_reads_gives_its_place_back`, `a_file_reply_keeps_room_for_its_next_part` |
| A pause, or a host at rest, changed how long a request may wait | Fixed: `a_pause_of_the_host_is_not_a_wait_for_a_worker`, `a_host_at_rest_does_not_stretch_a_wait` |
| A worker that ended still counted as busy | Fixed: `a_worker_that_ends_is_not_busy` |
| The stack of deep calls stayed with a small process | Fixed: `stacks_take_a_small_part_of_a_small_budget`, `calls_without_end_fail_only_their_request` |
| Requests that waited for memory could keep every worker from small ones | Fixed: `a_wait_for_memory_does_not_keep_the_last_worker` |

### CSS-1 · `kscript css`, security review · Open

23 December · Compiler maintainers, branch `feat/kscript-css`. New input parser and file writer: [css.rs](src/css.rs), [kscript-css.rs](src/bin/kscript-css.rs), [rules](docs/security.md#stylesheet-values), [tests](tests/stylesheets.rs). Independent review of `cd242051`: no value breakout or path escape; four findings, each fixed with a regression in `tests/stylesheets.rs` (partial writes and a target inside a target, the dead `#` id slot, `{$a}l(` building `url(`, `(min-width:px)`).

| Reviewer checks |
| --- |
| The scanner and a browser agree on strings, comments, escapes, unquoted `url(`, brackets and newlines, so no slot is classified in the wrong place |
| SCSS: `//` comments, `#{...}` inside strings and `url()`, nested quotes, and author text that could hide a `url(` |
| No value passes `safe_value`, the name check or the media check that can load a resource, end a declaration or `<style>`, or open a comment, including values joined with adjacent text or another slot |
| A quoted font name as a relative address in a property that takes a string |
| Property name versus value: `:` handling, `--` names, `var()` names, Sass maps and `@include` |
| Paths: linked sources, targets and folders, `..` in inputs, `--out` inside or above the input, case-folding clashes, the temporary file, races |
| Limits: 256 KiB source, 1 KiB value, 1,024 values, 4 MiB output, folder depth and entries |
| Dispatch and release: sibling only, `KSCRIPT_ENV`, setup upgrade from an install without `kscript-css`, uninstall |

Pre-existing on `main` (6db49c78), not from this change: `a_run_is_charged_for_what_it_holds_and_nothing_beside_it` and `scoped_navigation_resolves_only_eligible_exports` fail on macOS with `--all-features`.

### PAGE-1 · `<k:page>` and `let` lines in views, security review · Done

23 December · Compiler maintainers. The independent review passed kscript-lang #293 and #294 and kscript-libraries #140, with three low findings, all fixed. See [the rules](docs/blocks.md#the-document-of-a-page) and [the guard](docs/security.md#html-from-view-declarations).

| Finding | State |
| --- | --- |
| Text, a slot or `<k:raw>` text in `<head>` made a browser start the body there | Fixed, with other end tags and `noscript` text: `a_page_is_the_whole_view_and_its_parts_come_once` |
| A character reference hid a tag from the duplicate check | Fixed: the same test |
| `page` was not checked for access or generics like the escapers | Fixed: `the_value_of_a_page_is_the_librarys_page` |
| `let` first in another library's block had no test | Pinned: `an_action_is_refused_outside_a_component_and_its_word_stays_free` |

| Reviewed | Where |
| --- | --- |
| The library joins the document as text in the module that owns `Html` | `page` in `kscript/view`, `tests/view_page.py` in kscript-libraries |
| `head` and `body` cannot end early, repeat or sit in a branch | `document` in `src/views.rs`, `a_page_is_the_whole_view_and_its_parts_come_once` |
| Only the library's own type reaches `page` | `Markup::Page` in `src/compiler/markup.rs`, `the_value_of_a_page_is_the_librarys_page` |
| `let` lines before the fence give no other way to make `Html` | `Fences` in `src/modules.rs`, `let_lines_before_the_fence_are_locals_of_the_view` |

### ARGS-1 · Script arguments and the message of an uncaught throw, security review · Done

24 December · Compiler maintainers. Branch `feat/script-arguments`. The independent review found no way for a parameter, or a word after `--`, to become a grant, and none for a visitor to see a message. It found nine defects, all fixed. See [the rules](docs/language.md#script-arguments) and [the guards](docs/security.md#script-arguments).

| Finding | State |
| --- | --- |
| A built program named the wrong functions after a `throw` when an unused function was left out | Fixed: `every_program_names_the_same_functions_and_callers` |
| Generated Rust listed a caller twice when a handler passed the exception to another function | Fixed: the same test |
| `kscript run --env NAME FILE` was refused | Fixed: `run_environment_selection_is_locked_and_isolated` |
| A hidden parameter told the `oneOf` and `not` values of its type | Fixed: `what_a_value_may_be_is_told_unless_it_is_hidden` |
| Control characters in `oneOf` values reached the terminal | Fixed: the same test |
| A value under `not` was refused with the wrong reason | Fixed: the same test |
| `--help` of a built program stopped with a panic when nobody read it | Fixed: `nobody_has_to_read_the_help_of_a_built_program` |
| After the [trimming of built programs](docs/performance.md#what-a-native-program-leaves-out), a parameter in another alphabet was not suggested for its name in capitals. The review of that change found no other difference, no leak and no new grant | Fixed: `a_name_in_another_case_is_found_in_every_language` |
| The refusal of `--json=x` gave advice that does not work | Fixed, a sentence only |
| `docs/errors.md` said that `kscript bench` hides the message | Fixed, the page only |

| Executed | Only read |
| --- | --- |
| Random words and options against `kscript FILE`, a built program, generated Rust and the production CLI, and old scripts against the CLI before this change | A reading helper thread of generated Rust drops the exception it kept (`resume` in `src/native.rs`) |
| Places and callers of 16 programs in the three ways to run | The program that a named environment starts itself |
| `kscript serve`, `--serve --workers` and a built server: empty answer, no message in the log | Windows |
| `kscript test`, library commands and an imported `main` | |

A new option of KScript must be added to `TAKES` or `PLAIN` in `src/words.rs`: `every_option_in_the_help_is_kept_from_scripts`.

### FILES-1 · Changing files and asking a person, security review · Reviewed

24 December · Compiler maintainers · base `5f36371f`. New host operations, `--edit`, the `ask` right and system calls in `meter`. [Files](docs/security.md#changing-files), [asking](docs/security.md#asking-a-person), [progress](progress/2026-12-24-files-and-asking.md).

| Found by an independent review | Fixed, with the test |
| --- | --- |
| `hostRead` followed a link that took the place of the file after its check, out of the `--read` folder. Older than this change | `disk::tests::a_link_that_takes_the_place_of_a_checked_file_is_not_followed` |
| In a named environment Ctrl-C did nothing at a question, and at a password ended the process before its last steps | `asking::person::ctrl_c_at_a_question_lets_a_named_environment_clean_up` |
| The documents promised 10,000 items in a listing and `KS_ASK` in a job. It is about 6,000, and `KS_GRANT` when you build | Documents only |

| Checked | How |
| --- | --- |
| `--write` and an existing file, spellings of names, what an error says about a path outside, a package that asks without the right | Run |
| Echo after an answer, an error, Ctrl-C, Ctrl-D and Ctrl-Z, in the VM and in both kinds of standalone program | Run, macOS |
| `--edit` through a link or out of its folder | The tests of this repository and reading |
| A folder on the path that is swapped between check and call | Reading. Not prevented, and [the rules](docs/security.md#changing-files) say so |

Open: the Windows calls in `meter/src/terminal.rs` have never run. The Linux ones have only been built.
### BYTES-1 · Bytes, forms with files, downloads, security review · Reviewed

24 December · Compiler maintainers, `feat/binary-data` in both repositories. New input parser, new files below `--write` and two new delegations. [Rules](docs/security.md#files-from-outside), [progress](progress/2026-12-24-binary-data.md).

| Found by an independent review | Fixed, with the test |
| --- | --- |
| A form over 1 MiB was read before `user: auth.User` or the handler's own `->can` could refuse it, so anybody could fill the disk with eight of them | `large` in `file_uploads.py` |
| Eight forms at a time counted only those still on their way. Whole ones that waited for a worker or had one lay on the disk beside them | `a_large_body_keeps_its_place_until_its_request_ends` |
| One slow visitor could keep all eight places | `one_address_has_half_of_the_places_for_large_bodies` |
| The files of a `list<Photo>` did not count, so a form with several over 1 MiB answered 413 | `large` in `file_uploads.py` |
| 1 MiB of part heads full of `\"` took a worker 0.35 s. Now 0.015 s | `what_is_not_a_whole_form_has_no_parts` |
| A file was refused with `KS_GRANT` in the moment it got its name | `a_file_that_gets_its_name_is_not_refused` |
| A `rule size` near the largest `int` failed each large form with 500 | `large` in `file_uploads.py` |
| A request that failed while its form was still coming reset the connection, so its 500 was lost | `main` in `file_uploads.py` |

| Checked | How |
| --- | --- |
| Clear and unclear lengths, chunks, folded and repeated fields, a second request behind the first, hostile file names | Run, macOS |
| A package with `listen` alone that chooses, makes, alters or saves a file: directly, through a closure, a function value, `any`, JSON, a struct of its own, a guard or a provider of a parameter | Run: all refused |
| Bytes in `echo`, a text, JSON, an error, a loop and a cast | Run: a type error each |
| Eight forms of 120 MB at once and one of 1 GiB, saved | Run, macOS: peak memory 11,888 KB, 1,760 KB over the start |
| Downloads, `--fast` programs, Windows, a kill between the two names of a new file | Reading and the tests of both repositories |

| What it covered | Files |
| --- | --- |
| The form reader: boundaries across reads, heads, names, part and size limits, what is dropped | `src/bodies.rs` |
| The waiting file: no name on Unix, nobody else can open it on Windows, gone after a crash, eight at a time | `src/bodies.rs` |
| Guards run before a large body is read, and the second run cannot take another way in | `src/system.rs`, `accept` in `kscript/http` |
| `"write": true` and `"edit": true`: only for calls the application can reach, in the lock, no raw operation opened | `src/modules.rs`, `src/compiler/scoped.rs` |
| A download: name checked first, nothing left after a failure, no provider bytes after the end, stop of a run | `src/service.rs` |
| Early 413 and closing slow senders: how long a connection may stay | `src/system.rs` |
| `file(name)`: a change or a link between choosing and sending | `src/system.rs`, `src/disk.rs` |

Checked by the author with tests on macOS and in CI, and a form and three shown files in Chromium. Not run: Firefox, Safari, sound and video.

### ECHO-1 · Unstable test `echo::a_service_goes_on_when_nobody_reads_its_log` · Open

24 December · Found on `feat/binary-data`, not caused by it. One of its five requests got no `500` within 3 seconds on a GitHub Linux runner.

| Seen | Run |
| --- | --- |
| Failed, with this branch | Branch tests 51617092001 at `430e7dc0`. The full run 51617090412 of the same commit passed |
| Failed, on a branch without this code | Branch tests 51605384846, `feat/project-tests` |
| Passed | 13 of 13 runs alone on macOS |

Next: a compiler maintainer finds out whether the machine was busy or a request can really wait that long.

### TESTS-1 · Project tests, shared lock and rights for a test run, security review · Closed

24 December · Compiler maintainers · `feat/project-tests`, base `af8ce2db`. Reviewed by someone who did not write it. [Progress](progress/2026-12-24-project-tests.md).

| Change to review | Rule it must keep | Files |
| --- | --- | --- |
| The nearest `kscript.json` above a file is its project, up to eight folders up | An import never leaves the project, follows no link and enters no dependency or nested project | `src/modules.rs` |
| One lock with a list for each program | A program has only the rights of the packages on its own list. A run adds only packages without a right, and never with `--locked`. An older `kscript` refuses version 2 | `src/modules/locks.rs` |
| The editor walks the project for tests and locked programs | Reads only inside the folder that the person opened | `src/lsp/workspace.rs` |
| Rights for `kscript test` | Only from the command line. None for an `@example`, and no listener, connection or other program | `src/test_runner.rs`, `src/system.rs` `configure_test` |
| `hostTestRequest` | Only a package named `kscript/test-app` under a test may call it. The app gets no more than the test. One loopback pair whose peer is checked, and no open listener afterwards. Not in production | `src/test_app.rs`, `src/compiler.rs` |
| `--temp-data` runs a copy of the service program | A new folder that only the user can open, and it is deleted. The user's own configuration is never read | `src/test_data.rs` |
| Values and reasons in a report | A hidden value stays hidden. One bounded line without control characters. Never in a web answer or the log of a service | `src/checked.rs` |

Reproduce with `cargo test --locked --features host,ide,fast-build --test it -- test_ project_locks:: project_root:: lsp::`.

| Found and fixed | Regression test |
| --- | --- |
| A service that read ahead for the app of one test file answered the next file from the first one's data | `test_app::an_app_reads_the_data_of_its_own_test_file` |
| The test of a library could ask the app of the project around it | `test_app::the_test_of_a_library_does_not_ask_the_app_around_it` |
| `kscript lock` followed a path in the lock out of the project, and recorded the packages of a folder that is a project by now | `project_locks::a_lock_does_not_reach_a_program_outside_the_project` |
| A project further down with a missing package stopped `kscript lock --tests` | `project_locks::tests::a_project_further_down_does_not_stop_the_lock_of_the_tests` |
| The tests of a package ran with the rights of the run when `kscript.json` spelled its folder in another letter case (macOS, Windows) | `test_grants::the_tests_of_a_package_get_no_rights_from_a_run_of_the_project` |
| Another letter case of a program's name made a second list in the lock | `project_locks::a_program_is_in_the_lock_once_under_any_spelling` |
| With a lock in the project, the test or example of a library that imports a package with a right was refused, and the advised command did not help. 0.16.0 ran the example | `project_locks::tests::the_tests_of_a_library_are_locked_by_their_own_file` |
| Without a main program, the advised `kscript lock` failed with `KS_ENTRY` | `project_locks::a_project_without_a_main_program_is_told_a_command_that_works` |
| What the app printed was in the report without a bound | `test_app::what_an_app_printed_is_kept_to_the_end_of_it` |
| Ctrl-C left the data of the tests behind | `test_grants::a_run_that_is_stopped_leaves_no_data` |

| Checked | How |
| --- | --- |
| Locks: stale, edited by hand, of an older command, of another program, with a development package. Programs, tests and `kscript build` from them | Run on macOS |
| Imports through `..`, links, linked folders and another letter case | Run on macOS. Windows paths: read, and the tests in CI |
| Hidden values and control characters in a report | Run |
| A run that is stopped on Windows, and a folder with an open service program there | Read only |

Merged with BUNDLE-1 afterwards: a program's list holds the bundle members it names, and the editor compares an open file with that list. Tests: `library_bundles::a_second_program_has_the_members_it_names_on_its_own_list`, `a_member_with_a_right_joins_no_list_by_itself`, `completion::a_lock_of_several_programs_still_fits_an_open_file`.

Accepted: `kscript/test-app` is known by its name, not by a reviewed digest, because the call gives nothing that the test lacks. The copy of the service program is run from the temporary folder of the system, from a folder that only the user can open.

### SETTINGS-1 · Settings and environments, security review · Reviewed, tests in place

24 December · Compiler maintainers, branch `feat/settings` here and in kscript-libraries. Reviewed on 24 December by someone who wrote none of it. Rules: [settings](docs/security.md#settings-of-the-application). Tests: [tests/settings.rs](tests/settings.rs), `debug::protocol::a_program_has_its_settings_and_no_step_shows_a_secret`.

| Trace | Where |
| --- | --- |
| Only the application declares a block. Only the reviewed `kscript/settings`, or a package with `"host": ["settings"]`, reaches the calls | `find_settings` and `settings_host` in `src/compiler/settings.rs`, `reviewed` in `src/modules.rs` |
| The host looks up a name only when it is among the declared names that the compiler passes, and a name of the shell only with `--read-env` | `call` and `find` in `src/settings.rs`, `src/system.rs` |
| A hidden value is hidden before the library sees it. A hidden field takes none from a committed file | `call` in `src/settings.rs`, `secret` in `src/compiler/settings.rs` |
| `.env` files are read for a run, a test (`.env.test` only) and the debugger, never for a build. A link, a large file and a name of the shell in `${NAME}` are refused | `open`, `lines` and `value` in `src/modules/environment.rs` |
| Production is never chosen without its name | `pick` and `declared` in `src/modules/environment.rs` |
| The lock holds names, for each program. The digest of `kscript.json` leaves the values out | `Reached::of` in `src/modules/locks.rs`, `pinned` in `src/modules/manifest.rs` |
| The message of a deploy provider reaches the person on one line of at most 1,000 characters, and a hidden value in it stays hidden | `src/project_command.rs`, `tests/commands.rs` |
| A deployment plan has the names of the settings, never a value of a `.env` file or the shell. It loads the entry in the mode of a build, so no such file is read | `deployed` in `src/project_command.rs`, `settings_plan` in `src/compiler/settings.rs` |
| The names the server must have reach the target as `env(require:)`. The CLI writes them into the block it evaluates, after the lock is checked | `require` in `src/command_registry.rs` |
| A target sends a value, or stops and names it. A value with a mark of the host such as `${file:KEY}` is refused | In kscript-libraries: `deploy` in `kscript/run`, `literal` in `kscript/server`. The host itself refuses a mark whose name the plan does not declare |
| A file on the server of `kscript/systemd` `variables:` is read by root only. The receiver does not open it | `unit_file` in `remote/receiver.py` |

| Found by the review and fixed | Test in `tests/settings.rs` |
| --- | --- |
| A `kscript/run` project ran in production without its name: as the only environment, by `.env.production` or marked default. `--env none` still took `.env.local` | `production_runs_only_by_its_name_and_none_means_none` |
| A program carried every key of `kscript.json` and `config({..})`, also a password that no setting declares | `a_program_holds_no_committed_value_that_it_does_not_declare` |
| A `hidden` field inside a list took its value from `kscript.json`. A misspelt key there, and `"mail.from"`, were ignored | `a_committed_list_holds_no_secret_and_no_unknown_key` |
| `KS_MANIFEST` showed the line of a secret below a misspelt key or beside a syntax error, and named no key when two were wrong | `a_line_that_may_hold_a_value_is_only_named` in `src/modules/manifest.rs`, `a_wrong_manifest_says_where_and_what_was_meant` |
| A `.env` file that is a link, a folder or not UTF-8, and a shell value that no setting can hold, were errors without a name. A chain of `${NAME}` could take much memory | `a_file_that_cannot_be_read_is_named` |
| A package got nothing, without a word, for a line that cannot be read. One that calls the settings got an empty hint | `a_line_that_cannot_be_read_stops_a_delegated_package`, `a_package_that_reaches_for_the_settings_is_told_to_take_a_value` |
| A `KSCRIPT_ENV` line in `.env` that cannot be read was skipped, so another environment ran | `an_environment_is_chosen_for_a_reason_or_not_at_all` |
| `.env.local` beside a declared `production` was ignored. A setting read in `parallel` was refused | `a_file_of_ones_own_counts_beside_a_declared_production`, `an_entry_that_runs_beside_others_reads_a_setting` |

| Still open | Note |
| --- | --- |
| Names of variables on Windows, which ignores their case | Read only |
| Whether a value that is not `hidden` may stand in a built program and in a plan | Decided so: it is in a committed file already |
| The settings a test overrides do not reach the main program it asks | A gap, not a leak |
| The files that `docker build` of `kscript/server` gets | The image and its programs hold no `.env` file. The files still go to the Docker machine unless `.dockerignore` names them |

### LANE-1 · A lane of a queue stays behind when workers are killed · Open

24 December · kscript-libraries, owner: whoever works on `kscript/queue`. `tests/queue_insight.py` kills workers at random moments. In [one run](https://github.com/orimovo/kscript-libraries/actions/runs/51657965513/attempts/1) it ended with one `ks-lane-imports` row too many, and passed on the second attempt with the same commits. The cause is not known. It may be the test or the queue.

### CI-BYPASS-1 · Merge gate · Open

24 December · CI reviewer · base `caaa27ed` on `ci/branch-tests`. No file can fix this: it is a repository setting.

Four of the last 66 merged PRs reached main outside the queue, merged by hand with admin rights: #298, #299 and #300 before their CI run ended (their `ci-ok` then reported cancelled), and #305 behind main. Reproduce: compare `gh api repos/orimovo/kscript-lang/pulls/N --jq .merged_by.login,.merged_at` with `gh api repos/orimovo/kscript-lang/commits/HEAD_SHA/check-runs?check_name=ci-ok`.

Next owner: the repository owner decides whether agents may merge with `--admin`. The 62 merges by Mergify match the tree that was tested.

### ASKS-1 · Forms that ask the database, security review · Reviewed

24 December · Compiler maintainers, branch `feat/typed-forms`. Guests start queries before any sign-in. [Rules](docs/language.md#ask-a-model-about-a-field), [guard](docs/security.md#forms-that-ask-the-database), [progress](progress/2026-12-24-typed-forms.md#forms-that-ask-the-database).

| Trace | Where, and the test |
| --- | --- |
| A route that asks without a budget does not compile, and a budget is a declared function | `body_questions` and `budget` in `src/compiler/scoped/asks.rs`, `asks::a_route_that_asks_names_one_budget` |
| Order: guards, body, policy, budget, questions. A caller who is refused asks nothing | `ask_body` there, `asks::a_store_that_is_down_fails_the_request_and_a_refused_caller_asks_nothing` |
| A field is asked only when no entry names it and it passes its own rules again, read as the whole body was | `planned` in `src/form.rs`, `asks::an_absent_field_a_list_and_a_field_of_a_broken_rule` |
| `free` leaves out the record of the handler, never one the body or the query names | `ask_last` in `src/compiler/scoped/asks.rs`, `asks::the_record_being_edited_is_left_out` |
| A question that throws leaves through `fail` | The same test for the store, and `tests/form_asks.py` of kscript-libraries over HTTP |
| The model is called from the application, with the grants of its library | `ask_model` there. The routes package has no service grant in `tests/form_asks.py` |

Reviewed on 24 December by someone who wrote none of it. [What was tried](progress/2026-12-24-typed-forms.md#independent-review-of-the-ask-lines).

| Found | Severity | Test |
| --- | --- | --- |
| A hidden value from a block library skipped its question, and the handler ran. No library does this today | Low | `asks::a_hidden_value_is_refused_and_not_passed_over` |
| A typed path segment that no parameter reads was checked after the questions, or never when only the budget reads it and nothing was asked | Low | `asks::a_path_that_does_not_fit_asks_nothing` |
| The documented budget counted one address. 120 addresses made 240 reads | Medium | `/news` in `tests/form_asks.py` of kscript-libraries |

Accepted: a client that writes `X-Real-IP` itself, because no proxy sets it, has as many tries as it wants up to the limit for everyone. The compiler cannot know which header is true.

### BUNDLE-1 · One import for several libraries, security review · Reviewed

24 December · Compiler maintainers, branch `feat/library-bundles`, base `af8ce2db`. An independent review of the loader, the lock, `lib add`, `lib remove` and the editor. Tests: [tests/library_bundles.rs](tests/library_bundles.rs), on the VM and standalone. [Rules](docs/packages.md#decision-one-import-for-several-libraries), [guard](docs/security.md#members-of-a-bundle).

| Trace | Where |
| --- | --- |
| `web.member` in source, a type, a slot, a route literal and a block word becomes one alias `web.member`, which no source can declare | `rename`, `chain` and `word` in `src/modules/members.rs`, the `Names` scanner in `src/syntax.rs` |
| The member is the package the application chose, at its path and pin, and the naming file is the caller | `Loader::member` in `src/modules/members.rs`, `src/modules/grants.rs` |
| The lock holds the bundle's `exports` and one edge per member. The editor's looser check still compares the bytes of every file the lock holds | `Reached::of` and `verify_open` in `src/modules/locks.rs` |
| `lib add` writes one manifest or nothing, never a grant, never over an existing folder | `install`, `Made`, `publish` in `src/install.rs` |
| The needs of a new library come from compiling it alone with grants assumed in memory. Nothing runs and nothing is written | `needs`, `refusal` in `src/install.rs`, `probe` in `src/modules.rs` |
| `lib remove` deletes only a folder whose bytes match the pin and never through a link | `remove`, `untouched` in `src/install.rs` |

| Found by the review | Fixed, with the test |
| --- | --- |
| A member named `bootstrap` took over the language's own block: the listed route files and their guards were never loaded. A bundle update could do it | `only_the_entry_of_a_library_exports_an_import` |
| `lib remove` failed on a package with a broken manifest, a lost file or a link as its folder, so its permissions stayed | `a_broken_package_can_be_removed_with_its_permissions`, `a_linked_folder_is_neither_followed_nor_taken` |
| `lib add` over a link or a half-full folder, and with a kept package whose folder is lost, named no package | `an_add_names_the_package_whose_folder_is_incomplete` |
| `lib remove X X` said that the folder it had deleted was left | `a_package_named_twice_is_removed_once` |

| Checked, no problem | How |
| --- | --- |
| Denied and stale grants, a library that imports a bundle, a second program, edited locks, changed members, dev locks | Run |
| 8,400 altered programs with a bundle against the same with direct imports. None was accepted with a bundle only, and where both ran they printed the same | Run, VM |
| 483 entries without a bundle (examples, libraries, code in the docs) against `729430ce`: the same locks and the same generated code | Run |
| 18,000 calls of `lock`, `complete` and `describe` and 6,000 editor requests on broken files: no crash | Run |
| `lib add` and `lib remove` killed at 60 random moments each: `kscript.json` always whole. A killed run can leave `libraries/.add-PID` or a folder nothing declares. Nothing reads them, and the next `lib add` uses a whole folder or names a broken one | Run, macOS |

Not run: Windows and Linux.

### TESTGAPS-1 · Tests that notice a wrong change · Open, decisions owed

24 December · Reviewer of `test/close-gaps` · [what was proven](progress/2026-12-24-test-gaps.md#review-every-wrong-change-put-back). Each row was read in the source unless it says run.

| Finding | Evidence | Owed |
| --- | --- | --- |
| The installer with `wget` 2 and no curl downloaded nothing. Fixed | [Record](progress/2026-12-29-installer-wget.md), `tests/installer/wget.py` | Security read of the change |
| BusyBox `wget` | Refused with a reason, `tests/installer/wget.py` | Nothing |
| `install.ps1` | Redirects and a changed file, `tests/installer/powershell.py` | Nothing |
| A PR decides its own gate: `tools/ci_platforms.py`, `ci.yml` and `check.py` are read from the PR | Read. The ruleset asks for `ci-ok` and no approval | A required review for `.github/` and `tools/`, or the gate's files read from main |
| Files that count as "no library run needed" but shape the build | Read: `tools/debian12.sh`, `tests/fixtures/kscript.tmLanguage.json`, `docs/*.md` and `README.md` that the CLI embeds, `install.ps1` | Decide per file |
| The library job passes with one check | Read: `passed >= 1` | A lowest count, or the list of expected checks |
| `isPrivate` is false for NAT64, 6to4 and `::a.b.c.d` forms of a private IPv4 address, `0.0.0.0/8` other than `0.0.0.0`, `198.18.0.0/15` and `192.0.0.0/24` | Read, `src/domain.rs` | Decide which count as private |
| `in`, `contains` and `==` compare an address as written: `::ffff:10.0.0.1` is not in `10.0.0.0/8` | Read | Decide. A deny list written with IPv4 ranges misses the IPv6 form |
| Terminal output keeps characters that change the reading direction, such as U+202E | Read, `src/terminal.rs` uses `is_control` | Decide |
| `emit-rust` prints source text as it is | Read | Decide |
| An accepted socket on macOS can be inherited by a program started at that moment | Read. The start lock covers pipes, not `accept` | Measure |
| A start that hangs in `spawn` holds every other start on macOS | Read | Accepted or a deadline |
| `written` in `src/runtime.rs` and lists of lists in `src/compiler/exposure.rs` have no test that fails | Run: both wrong changes pass the whole suite | A program that reaches them, or remove the second check |

### MCP-1 · The assistant server, security and correctness review · Reviewed

24 December · Independent reviewer of `feat/assistant-server`, both repositories, with main (343, libraries 162) merged in. Files: `src/assistant.rs`, `src/assistant/`, the `.mcp.json` part of `src/agents.rs`, `src/stdio.rs`, `kscript/mcp` 0.2.0, the Cursor part of `kscript/ide` 0.5.12.

| Found and fixed | Test |
| --- | --- |
| A batch of 32 runs could keep the server busy for 160 seconds, 32 times 5 | `one_message_cannot_keep_the_server_busy_for_long` |
| `kscript agents --check` failed in CI after `lib get --omit=dev,local`, because `AGENTS.md` followed the selection of the computer | `a_selection_of_this_computer_changes_no_guide` |
| A run that was refused told the assistant to add the right to `kscript.json`, which opens the project and does not help the run | `the_code_tools_reach_the_host` |
| A header value with a bare line feed or NUL was accepted, and a head could be 8 KiB too long | `web_pages_foreign_names_and_wrong_tokens_are_refused` |
| A client with the token that reads slowly kept its place without end | `a_slow_reader_does_not_keep_its_place` |
| `lookup` of `->replace` gave functions of libraries, and `compose()` gave nothing | `the_host_answers_docs_asks_from_its_own_list_only` |
| An empty line got a parse error. The old server skipped it | `invalid_inputs_do_not_expose_resources_or_interrupt_the_session` |
| `read_doc` past the end told the assistant to update the docs library | `mcp.test.kscript` |
| `list_make_commands` left out how to start a project | `mcp.test.kscript` |
| Cursor got the link when a folder was opened through one, and the CLI refuses it | `tests/ide/check.js` |

| Attacked, nothing found | How |
| --- | --- |
| Files, folders, network, environment, programs, service, imports and host calls from `run_code`, endless loops, memory, output, protocol text on its output | Run, macOS |
| 24 names for `file`, links to a file and a folder, `..`, imports through a link, packages outside the project, broken manifests | Run, macOS. No file changed |
| Code nested to 5,000 levels, 64 KiB of one shape, 1 MiB files, JSON nested to 60,000 levels, wrong types, duplicate keys and IDs | Run, macOS, over both transports |
| Web pages: `Origin`, `Host`, `GET`, simple content types, `OPTIONS`, no token, half a request, a client that leaves | Run with a client of our own, and a page in Chromium on another port, also with the real token: 401 for an image, 403 for every `fetch`, preflight and beacon |
| The token: not in the process list, a variable or a file | Run, macOS |
| `.mcp.json`: 18 odd files, links, a folder, a FIFO, a hard link, modes 600 and 400 | Run, macOS |
| The token on Windows | Read in the source of Rust 1.91.1: `ProcessPrng`, 128 bits for each new thread. [Good enough, with a condition](docs/processes.md#the-assistant-server) |

The production command has 2,361,536 bytes on this Mac with and without this branch.

Left: a server that is killed during a run leaves its folder in the temporary folder, and the script ends after 5 seconds. Not run: Windows and Linux by hand, Cursor, VS Code and Claude Code.

### EDITOR-1 · Folders of a trusted window, and formatting in place · Reviewed, other platforms owed

24 December · Compiler maintainers, branch `feat/editor-tools` here and in kscript-libraries, base `45845f40`. [What changed](progress/2026-12-24-editor-tools.md). Tests: [projects.rs](tests/lsp/protocol/projects.rs), [formatter.rs](tests/formatter.rs), `tests/ide/check.js` in kscript-libraries.

| Rule to review | Where |
| --- | --- |
| Only `--workspace DIR`, up to 8 times, lets the server read. No message, setting of a workspace, import, link or event adds a folder | `path`, `readable`, `project`, `refresh` in `src/lsp/workspace.rs`, `stays_inside` in `src/modules/buffers.rs` |
| An editor check loads through the real loader, with the text of open files in place of the file on disk. It writes nothing, runs nothing and never writes a lock | `check` in `src/lsp/checks.rs`, `Reads` in `src/modules/buffers.rs` |
| The extension reads a window only when it is trusted, and `kscript.project.auto` counts in user settings only | `folders`, `folderOf` in `project.js` |
| The client answers one request of the server, which names patterns and no folder | `receive` in `lsp.js`, `watchFiles` in `project.js` |
| `kscript fmt` never writes through a link, into a library, or over a file that changed since it was read. The new file gets the permissions of the old one | `src/bin/kscript-fmt.rs`, `src/in_place.rs` |
| `kscript check --fix` writes only edits marked `certain`, only in the project of the program, and never in a pinned library or through a link | `src/mend.rs`, `src/fixes.rs`, each `certain` in `src/` |
| Mistakes come from compiling a smaller program. Nothing is ever built, locked or run from it | `src/modules/mistakes.rs` |

[Independent review](progress/2026-12-24-editor-tools.md#independent-review), 24 December: no way to more rights or to a file outside the folders. Fixed: a named link to a folder was followed, any named file was rewritten, and each key in a file with many mistakes was checked by itself.

[Second independent review](progress/2026-12-24-editor-tools.md#second-independent-review), 24 December: no write outside the project but through a named link, now refused. Fixed: `kscript fmt` rewrote installed libraries when a `kscript.json` could not be read, and four kinds of edit were called certain and were not.

Not run: Windows, Linux, a real VS Code window, the library tests with this branch.

### EDITOR-2 · Rights and questions of the debugger · Reviewed, other platforms owed

24 December · Compiler maintainers, branch `feat/editor-tools` here and in kscript-libraries. [What changed](progress/2026-12-24-editor-tools.md#the-debugger). Tests: [debug.rs](tests/debug.rs), `debugRights` in `tests/ide/check.js` in kscript-libraries.

| Rule to review | Where |
| --- | --- |
| Rights come from the command line of `kscript debug` only. A `launch` with one is refused | `Launch::read`, `rights` in `src/debug.rs`, `configure_debug` in `src/system.rs` |
| A launch configuration only asks. A person answers in a modal dialog with full paths. A remembered answer fits one folder, program and list of rights | `rights`, `agree`, `prepare` in `debugger.js` |
| `env` reaches `hostEnv` after its check, and no started program | `given` in `src/system.rs` |
| A question reaches no host and changes nothing. It calls a function of the program only when no body it can reach acts | `parse`, `pure`, `acts` in `src/compiler/inspect.rs`, `run` in `src/debug/ask.rs`, `function` in `src/runtime.rs` |
| `kscript debug FILE` is a client of the same server. Its rights are those of the command line | `src/debug/talk.rs`, `script_words` in `src/main.rs` |
| Nothing hidden is shown, compared or measured, also behind `any` | `tests` in `src/debug/ask.rs`, `variable` in `src/debug/view.rs` |
| Paused time moves the deadlines and nothing else | `Clocks` in `src/system.rs` |
| An editor that leaves ends the program, at the latest after two seconds | `give` in `src/debug/wire.rs` |
| None of it is in the production command | `#[cfg(feature = "debug")]` in `src/vm.rs`, `src/runtime.rs`, `src/system.rs` |

[Independent review](progress/2026-12-24-editor-tools.md#independent-review), 24 December: no question acted or showed a hidden value, and no launch got a right. Fixed: a program that prints outlived an editor that had stopped reading.

[Second independent review](progress/2026-12-24-editor-tools.md#second-independent-review), 24 December: no function called by a question acted, showed a hidden value or changed one. Fixed: a question that threw replaced the error that the program was stopped at.

### SCRIPTS-FILES-1 · Questions, files and programs for scripts · Reviewed

25 December · Compiler maintainers, branch `feat/script-files` here and in kscript-libraries. [What changed](progress/2026-12-24-script-files.md).

| Rule to review | Where |
| --- | --- |
| A package gets a function of the application called through `terminal.askAs` only with every right that the function needs. The application itself needs none | `passed_functions`, `check_deferred_grants` in `src/compiler/scoped.rs`, `packages` in `tests/terminal.py` of kscript-libraries |
| `--exec` can name eight programs, `keep:` passes a variable only with `--read-env`, and a package cannot say how a program runs | `named`, `chosen`, `run` in `src/process.rs`, `hostProcess` in `src/compiler.rs` and in `src/system.rs` |
| `--app-data` gives the folders of one application and nothing else, never to a package. A folder of another program is not taken over | `src/app_folders.rs`, `app` in `src/system.rs`, `app_name` in `src/modules.rs`, `APP_DATA` in `src/compiler/scoped.rs` |
| A name below a granted folder is a `Place`: on Linux and macOS its folder is open and its path starts there. Work with the `Place`, never with a path put together again from names. Inside `settled` use `look`, not `metadata`, so that one second stays one second | `Place`, `resolve`, `look` in `src/system.rs`, `a_folder_that_is_swapped_for_a_link_leads_nowhere_else` in `src/disk/tests.rs` |
| `hostReadLines` checks and opens the name at each call and gives `KS_FILE_CHANGED` when it belongs to another file now | `src/lines.rs`, `src/lines/tests.rs` |
| A `for` calls the `part()` of the file that declares the struct with the checks of a written call | `part_method`, `each_part` in `src/compiler/iteration.rs` |
| Only the result of a `fn` with a written type can be caught. Any other check stays fatal | `typed` of `Lambda`, `late` of `Handler` in `src/compiler/scoped.rs` |

Reviewed on 25 December by somebody who built none of it: [what was attacked and repaired](progress/2026-12-25-script-files-review.md). `--app-data` had [a reading of its own](progress/2026-12-25-app-folders-review.md) on the same day. Open: `askAs` cannot ask again when `toInt()` meets a number that is too large, until such a failure has a name on `feat/scripts`.

**27 December · `feat/lib-update-global` security review (static, of 3783b35c..31296980).** No path to a right without `kscript lock`, and no unverified download. Fixed: the installer test and the catalogue pin ([record](progress/2026-12-27-catalogue-per-channel.md)). Open, none blocking, Parity Lead: `kscript lock` also accepts development-only rights and a terminal does not list them; that renewal runs with `KSCRIPT_ENV=prod`; a failed `versions/default` removal reports an installed update as failed; the plain production installer replaces a candidate with the older final release without a word (a developer install is refused for its older catalogue); `packages.md` says `check` leaves the lock alone but writes it. Missing tests: a lost pin or publisher; an unpinned `kscript/` name; a moved path. The installer tests give both channels one digest, so a mixed-up pair would pass. `-r CODE --locked` prints `KS_LOCK_UPDATED` before it refuses. The owner decided on 27 December that an own library that holds a right may run changed code after a pull, with `--locked` as the guard.
